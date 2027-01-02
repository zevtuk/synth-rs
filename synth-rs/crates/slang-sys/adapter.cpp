// A compilation lives only during compile_sv. Copy resolved data, never
// expose a slang pointer through the C ABI.
#include "slang/ast/Compilation.h"
#include "slang/ast/EvalContext.h"
#include "slang/ast/TimingControl.h"
#include "slang/ast/expressions/AssignmentExpressions.h"
#include "slang/ast/expressions/CallExpression.h"
#include "slang/ast/expressions/ConversionExpression.h"
#include "slang/ast/expressions/MiscExpressions.h"
#include "slang/ast/expressions/LiteralExpressions.h"
#include "slang/syntax/AllSyntax.h"
#include "slang/ast/expressions/OperatorExpressions.h"
#include "slang/ast/expressions/SelectExpressions.h"
#include "slang/ast/statements/ConditionalStatements.h"
#include "slang/ast/statements/LoopStatements.h"
#include "slang/ast/statements/MiscStatements.h"
#include "slang/ast/symbols/BlockSymbols.h"
#include "slang/ast/symbols/CompilationUnitSymbols.h"
#include "slang/ast/symbols/InstanceSymbols.h"
#include "slang/ast/symbols/MemberSymbols.h"
#include "slang/ast/symbols/ParameterSymbols.h"
#include "slang/ast/symbols/PortSymbols.h"
#include "slang/ast/symbols/SubroutineSymbols.h"
#include "slang/ast/symbols/VariableSymbols.h"
#include "slang/ast/types/AllTypes.h"
#include "slang/ast/types/NetType.h"
#include "slang/ast/types/Type.h"
#include "slang/diagnostics/DiagnosticEngine.h"
#include "slang/syntax/SyntaxTree.h"
#include "slang/text/SourceManager.h"
#include "slang/parsing/Parser.h"
#include "slang/parsing/Preprocessor.h"
#include <deque>
#include <unordered_map>
#include <unordered_set>
#include <memory>

using namespace slang;
using namespace slang::ast;
namespace {
struct Node {
  std::string tag, text;
  size_t file, start, end;
  uint32_t width = 0, sign = 0, fieldOffset = 0, unpacked = 0;
  std::vector<int32_t> ranges;
  std::vector<size_t> children;
  void add(size_t id) { children.push_back(id); }
};
struct Failure {
  SourceRange range;
  std::string message;
};
SourceRange loc(const Symbol &s) {
  if (auto syntax = s.getSyntax())
    return syntax->sourceRange();
  return {s.location, s.location};
}
std::string_view netTag(const NetSymbol &net) {
  if (net.getDelay() || net.getDriveStrength().first || net.isImplicit)
    throw Failure{loc(net), "unsupported net"};
  switch (net.netType.netKind) {
  case NetType::Wire:
    return "net";
  case NetType::WAnd:
  case NetType::TriAnd:
    return "wand";
  case NetType::WOr:
  case NetType::TriOr:
    return "wor";
  default:
    throw Failure{loc(net), "unsupported net"};
  }
}
// An unknown return literal in an automatic package helper is irrelevant
// only if the declaration is its sole identifier occurrence across *all*
// expanded trees. Even a folded call, import or ambiguous name blocks this.
struct PackageReturns {
  std::unordered_map<std::string, SourceRange> pending;

  bool defer(const syntax::SyntaxNode *node, SourceRange location) {
    using K = syntax::SyntaxKind;
    if (node->kind != K::IntegerVectorExpression || !node->parent ||
        node->parent->kind != K::ReturnStatement)
      return false;
    while (node && node->kind != K::FunctionDeclaration)
      node = node->parent;
    if (!node)
      return false;
    auto &proto = *node->as<syntax::FunctionDeclarationSyntax>().prototype;
    auto parent = node->parent;
    if (parent && parent->kind == K::SyntaxList)
      parent = parent->parent;
    if (!parent || parent->kind != K::PackageDeclaration ||
        proto.lifetime.kind != parsing::TokenKind::AutomaticKeyword ||
        proto.name->kind != K::IdentifierName)
      return false;
    pending.emplace(proto.name->getFirstToken().valueText(), location);
    return true;
  }

  void verify(const std::vector<std::shared_ptr<syntax::SyntaxTree>> &trees) {
    if (pending.empty())
      return;
    std::unordered_set<std::string> seen;
    for (auto &tree : trees) {
      std::vector<const syntax::SyntaxNode *> todo{&tree->root()};
      while (!todo.empty()) {
        auto node = todo.back();
        todo.pop_back();
        for (size_t i = 0; i < node->getChildCount(); ++i) {
          if (auto child = node->childNode(i)) {
            todo.push_back(child);
            continue;
          }
          auto t = node->childToken(i);
          if (!t || t.kind != parsing::TokenKind::Identifier)
            continue;
          auto it = pending.find(std::string(t.valueText()));
          if (it != pending.end() && !seen.insert(it->first).second)
            throw Failure{it->second, "four-state literal"};
        }
      }
    }
    for (auto &[name, location] : pending)
      if (!seen.contains(name))
        throw Failure{location, "four-state literal"};
  }
};

// A folded expression can mask a four-state literal. Reject it before
// copying constants, even if the final value happens to be two-state.
void checkSyntax(const syntax::SyntaxTree &tree, const std::vector<SourceRange> &masks,
                 PackageReturns &returns) {
  using namespace parsing;
  std::vector<const syntax::SyntaxNode *> todo{&tree.root()};
  while (!todo.empty()) {
    auto node = todo.back();
    todo.pop_back();
    if (node->kind == syntax::SyntaxKind::AttributeInstance) {
      for (auto spec : node->as<syntax::AttributeInstanceSyntax>().specs) {
        if (spec->name.valueText() != "src" || !spec->value)
          throw Failure{spec->sourceRange(), "unsupported synthesis attribute"};
      }
    }
    for (size_t i = 0; i < node->getChildCount(); i++) {
      if (auto child = node->childNode(i)) {
        todo.push_back(child);
        continue;
      }
      auto token = node->childToken(i);
      if (!token)
        continue;
      if ((token.kind == TokenKind::IntegerLiteral &&
           token.intValue().hasUnknown()) ||
          (token.kind == TokenKind::UnbasedUnsizedLiteral &&
           token.bitValue().isUnknown()))
        if (std::none_of(masks.begin(), masks.end(), [&](SourceRange r) {
              return r.start().buffer() == token.location().buffer() &&
                     r.start().offset() <= token.location().offset() &&
                     r.end().offset() >= token.range().end().offset();
            }) && !returns.defer(node, token.range()))
          throw Failure{token.range(), "four-state literal"};
    }
  }
}
// Return only complete diagnostic statements. The Rust profile separately
// checks guard boundaries, preprocessing directives and uncovered text.
bool diagnostic(const syntax::SyntaxNode &root, const std::unordered_set<std::string> &callable) {
  using K = syntax::SyntaxKind;
  std::vector<const syntax::SyntaxNode *> todo{&root};
  bool assertion = false;
  while (!todo.empty()) {
    auto node = todo.back();
    todo.pop_back();
    switch (node->kind) {
    case K::ImmediateAssertStatement:
    case K::ImmediateAssumeStatement:
    case K::AssertPropertyStatement:
      assertion = true;
      break;
    case K::IdentifierName:
      if (callable.contains(std::string(node->getFirstToken().valueText())))
        return false;
      break;
    case K::InvocationExpression:
      if (node->as<syntax::InvocationExpressionSyntax>().left->kind != K::SystemName)
        return false;
      break;
    case K::SystemName: {
      auto name = node->getFirstToken().rawText();
      if (name != "$error" && name != "$fatal" && name != "$stable" && name != "$time")
        return false;
      break;
    }
    case K::ExpressionStatement:
      if (!node->parent || node->parent->kind != K::ElseClause ||
          (node->getFirstToken().rawText() != "$error" && node->getFirstToken().rawText() != "$fatal"))
        return false;
      break;
    case K::InitialBlock:
    case K::SequentialBlockStatement:
    case K::SyntaxList:
    case K::SeparatedList:
    case K::ConcurrentAssertionMember:
    case K::NamedLabel:
    case K::ActionBlock:
    case K::EmptyStatement:
    case K::ElseClause:
    case K::ArgumentList:
    case K::OrderedArgument:
    case K::IntegerLiteralExpression:
    case K::IntegerVectorExpression:
    case K::StringLiteralExpression:
    case K::ParenthesizedExpression:
    case K::CastExpression:
    case K::LogicalAndExpression:
    case K::LogicalOrExpression:
    case K::UnaryLogicalNotExpression:
    case K::UnaryBitwiseNotExpression:
    case K::EqualityExpression:
    case K::GreaterThanExpression:
    case K::PropertySpec:
    case K::EventControl:
    case K::ParenthesizedEventExpression:
    case K::ParenthesizedSequenceExpr:
    case K::ExpressionOrDist:
    case K::EventControlWithExpression:
    case K::SignalEventExpression:
    case K::DisableIff:
    case K::SimplePropertyExpr:
    case K::SimpleSequenceExpr:
    case K::ImplicationPropertyExpr:
    case K::ParenthesizedPropertyExpr:
      break;
    default:
      return false;
    }
    for (size_t i = 0; i < node->getChildCount(); ++i) {
      if (auto child = node->childNode(i))
        todo.push_back(child);
      else if (auto t = node->childToken(i); t && t.isMissing())
        return false;
    }
  }
  return assertion;
}

struct Snapshot {
  // Valid only during compilation. Returned records own all strings.
  SourceManager *sm = nullptr;
  std::unordered_map<uint32_t, size_t> indices;
  std::vector<std::pair<std::string, std::string>> files;

  size_t fileIndex(BufferID id) {
    auto [it, added] = indices.emplace(id.getId(), files.size());
    if (added) {
      auto text = sm->getSourceText(id);
      if (text.ends_with('\0'))
        text.remove_suffix(1);
      files.emplace_back(sm->getRawFileName(id), text);
    }
    return it->second;
  }

  std::string context(SourceLocation loc) {
    std::string result;
    auto describe = [&](SourceLocation pos) {
      return std::string(sm->getRawFileName(pos.buffer())) + ":" +
             std::to_string(sm->getLineNumber(pos)) + ":" +
             std::to_string(sm->getColumnNumber(pos));
    };
    if (sm->isMacroLoc(loc)) {
      auto def = sm->getFullyOriginalLoc(loc);
      result += "\nexpanded from " + std::string(sm->getMacroName(loc)) +
                " at " + describe(def);
      loc = def;
    }
    while (loc && loc != SourceLocation::NoLocation) {
      loc = sm->getIncludedFrom(loc.buffer());
      if (loc) {
        loc = sm->getFullyExpandedLoc(loc);
        result += "\nincluded from " + describe(loc);
      }
    }
    return result;
  }

  std::deque<Node> nodes;
  size_t expansions = 0;
  std::unordered_map<const Symbol *, std::string> locals;
  // Refuse deeply nested imports before recursive traversal exhausts the
  // caller's stack. Sibling expressions and expanded loops reuse the budget.
  size_t depth = 0;
  struct Frame {
    size_t &depth;
    Frame(size_t &depth, SourceRange s) : depth(depth) {
      if (++depth > 128)
        throw Failure{s, "nesting limit"};
    }
    ~Frame() { --depth; }
  };
  // Packed unions must be aliases of identical storage, including when
  // nested in another aggregate. Slang diagnoses unequal ordinary members.
  std::unordered_set<const Type *> checkedTypes;
  void checkPacked(const Type &type, SourceRange s) {
    auto &t = type.getCanonicalType();
    if (!checkedTypes.insert(&t).second)
      return;
    Frame frame(depth, s);
    if (!t.isIntegral() || t.getBitWidth() > 65536)
      throw Failure{s, "unsupported type"};
    if (t.isPackedArray())
      checkPacked(*t.getArrayElementType(), s);
    else if (t.isPackedUnion()) {
      auto &u = t.as<PackedUnionType>();
      if (u.isSoft || u.isTagged)
        throw Failure{s, "soft or tagged packed union"};
      for (auto &f : u.membersOfType<FieldSymbol>())
        checkPacked(f.getType(), loc(f));
    } else if (t.isStruct()) {
      for (auto &f : t.as<PackedStructType>().membersOfType<FieldSymbol>())
        checkPacked(f.getType(), loc(f));
    }
  }

  size_t make(std::string_view tag, SourceRange s, std::string_view text = {},
              const Type *t = nullptr) {
    if (nodes.size() >= 1000000)
      throw Failure{s, "record limit"};
    auto a = sm->getFullyExpandedLoc(s.start());
    auto b = sm->getFullyExpandedLoc(s.end());
    if (!a || a == SourceLocation::NoLocation)
      a = b = {};
    // Cross-buffer ranges have no contiguous byte representation.
    if (b.buffer() != a.buffer() || b.offset() < a.offset())
      b = a;
    auto &n = nodes.emplace_back(std::string(tag), std::string(text),
                                 a ? fileIndex(a.buffer()) : 0,
                                 a.offset(), b.offset());
    if (t) {
      while (t->isUnpackedArray()) {
        if (t->isDynamicallySizedArray() || t->isAssociativeArray())
          throw Failure{s, "dynamic array"};
        ++n.unpacked;
        auto r = t->getFixedRange();
        n.ranges.insert(n.ranges.end(), {r.left, r.right});
        t = t->getArrayElementType();
      }
      checkPacked(*t, s);
      n.width = t->getBitWidth();
      n.sign |= t->isSigned();
      // Retain the enum base range and include the element's bit width in
      // the dimension product for packed arrays of multi-bit aggregates.
      bool array = t->isPackedArray();
      if (t->isEnum())
        t = &t->getCanonicalType().as<EnumType>().baseType;
      while (t->isPackedArray()) {
        auto r = t->getFixedRange();
        n.ranges.insert(n.ranges.end(), {r.left, r.right});
        t = t->getArrayElementType();
      }
      if (array && t->getBitWidth() > 1)
        n.ranges.insert(n.ranges.end(), {int32_t(t->getBitWidth() - 1), 0});
    }
    return nodes.size() - 1;
  }
  std::unordered_set<const SubroutineSymbol *> activeCalls;
  size_t subroutine(const CallExpression &call, EvalContext &caller) {
    auto s = call.sourceRange;
    auto &sub = *std::get<const SubroutineSymbol *>(call.subroutine);
    bool task = sub.subroutineKind == SubroutineKind::Task;
    if (call.thisClass() || sub.defaultLifetime != VariableLifetime::Automatic ||
        (!task && (!sub.returnValVar || !sub.getReturnType().isIntegral())))
      throw Failure{s, "expected automatic task or packed function"};
    if (activeCalls.contains(&sub))
      throw Failure{s, "recursive call to " + std::string(sub.name)};
    if (activeCalls.size() >= 32 || ++expansions > 16384)
      throw Failure{s, "call expansion limit"};
    auto args = call.arguments();
    auto formals = sub.getArguments();
    if (args.size() != formals.size())
      throw Failure{s, "argument count"};
    auto tag = task ? "task" : sub.hasOutputArgs() ? "function_out" : "function";
    auto id = make(tag, s, sub.name, task ? nullptr : &sub.getReturnType());
    // Resolve actuals in the caller before binding the callee. f(f(x))
    // invokes two independent frames and is not recursive.
    decltype(locals) bindings;
    for (size_t i = 0; i < args.size(); ++i) {
      auto &f = *formals[i];
      auto actual = args[i];
      if (!f.getType().isIntegral() || f.direction == ArgumentDirection::Ref)
        throw Failure{s, "unsupported formal argument"};
      if (f.direction != ArgumentDirection::In) {
        if (actual->kind != ExpressionKind::Assignment)
          throw Failure{s, "expected writable task argument"};
        actual = &actual->as<AssignmentExpression>().left();
      }
      auto name = "$arg$" + std::to_string(nodes.size());
      bindings.emplace(&f, name);
      auto arg = make(toString(f.direction), s, name, &f.getType());
      nodes[id].add(arg);
      nodes[arg].add(expr(*actual, caller));
    }
    if (!task) {
      auto name = "$result$" + std::to_string(id);
      bindings.emplace(sub.returnValVar, name);
      nodes[id].add(make("result", s, name, &sub.getReturnType()));
    }
    activeCalls.insert(&sub);
    locals.swap(bindings);
    EvalContext ctx(sub);
    ctx.pushEmptyFrame();
    try {
      nodes[id].add(stmt(sub.getBody(), ctx));
    } catch (const Failure &err) {
      throw Failure{s, "in " + std::string(sub.name) + ": " + err.message};
    }
    ctx.popFrame();
    locals.swap(bindings);
    activeCalls.erase(&sub);
    return id;
  }
  bool settled = false;
  std::vector<SourceRange> masks;

  // Only finite, constant propagation delays and ordinary driving
  // strengths can be ignored at a settled single-driver boundary.
  template<typename T>
  void drive(const T &driver, EvalContext &ctx) {
    const TimingControl *delay = driver.getDelay();
    auto [zero, one] = driver.getDriveStrength();
    auto s = loc(driver);
    if (!settled && (delay || zero || one))
      throw Failure{s, "delay or strength"};
    if (zero == DriveStrength::HighZ || one == DriveStrength::HighZ)
      throw Failure{s, "high impedance strength"};
    if (!delay)
      return;
    const Expression *value = nullptr;
    if (delay->kind == TimingControlKind::Delay)
      value = &delay->as<DelayControl>().expr;
    else if (delay->kind == TimingControlKind::Delay3) {
      auto &d = delay->as<Delay3Control>();
      if (!d.expr2 && !d.expr3)
        value = &d.expr1;
    }
    if (value && value->kind == ExpressionKind::IntegerLiteral) {
      auto v = value->eval(ctx);
      if (v.isInteger()) {
        auto amount = v.integer().as<int64_t>();
        if (amount && *amount >= 0 && *amount <= 65535)
          return;
      }
    }
    throw Failure{s, "expected one literal delay in 0..65535"};
  }
  size_t pattern(const Expression &e, EvalContext &ctx, bool zOnly) {
    auto raw = &e;
    while (raw->kind == ExpressionKind::Conversion &&
           raw->as<ConversionExpression>().isImplicit())
      raw = &raw->as<ConversionExpression>().operand();
    if (raw->kind == ExpressionKind::IntegerLiteral) {
      auto val = e.eval(ctx);
      if (val.isInteger() && val.integer().hasUnknown()) {
        auto &v = val.integer();
        if (v.getBitWidth() > 65536)
          throw Failure{e.sourceRange, "pattern width limit"};
        std::string bits;
        for (int32_t j = v.getBitWidth(); j--;) {
          auto b = v[j];
          if (zOnly && b.value == logic_t::x.value)
            throw Failure{e.sourceRange, "X in casez pattern"};
          bits += b.isUnknown() ? '?' : bool(b) ? '1' : '0';
        }
        masks.push_back(raw->sourceRange);
        return make("mask", e.sourceRange, bits, e.type);
      }
    }
    return expr(e, ctx);
  }
  // Slang binds a compound update as a binary operation referring to the
  // captured lvalue. Preserve its implicit conversions on both sides of
  // the operation. Only a plain variable is safe to read again here.
  size_t compound(const Expression &e, const AssignmentExpression &assignment,
                  EvalContext &ctx, bool operand = false) {
    auto s = e.sourceRange;
    Frame frame(depth, s);
    if (e.kind == ExpressionKind::Conversion) {
      auto &c = e.as<ConversionExpression>();
      if (c.isImplicit()) {
        auto i = make("convert", s, toString(c.conversionKind), e.type);
        nodes[i].add(compound(c.operand(), assignment, ctx, operand));
        return i;
      }
    }
    if (operand && e.kind == ExpressionKind::LValueReference)
      return expr(assignment.left(), ctx);
    if (!operand && e.kind == ExpressionKind::BinaryOp) {
      auto &b = e.as<BinaryExpression>();
      if (b.op == *assignment.op) {
        auto i = make("binary", s, toString(b.op), e.type);
        nodes[i].add(compound(b.left(), assignment, ctx, true));
        nodes[i].add(expr(b.right(), ctx));
        return i;
      }
    }
    throw Failure{s, "unsupported compound assignment expression"};
  }
  size_t expr(const Expression &e, EvalContext &ctx) {
    auto s = e.sourceRange;
    Frame frame(depth, s);
    auto t = &*e.type;
    using K = ExpressionKind;
    auto mk = [&](std::string_view tag, std::string_view name = {}) {
      return make(tag, s, name, t);
    };
    if (e.kind == K::Assignment) {
      auto &a = e.as<AssignmentExpression>();
      if (a.timingControl)
        throw Failure{s, "timed assignment"};
      if (a.op && (a.isNonBlocking() || a.left().kind != K::NamedValue ||
                   !a.left().type->isIntegral()))
        throw Failure{s, "compound assignment requires a named integral variable"};
      auto i = make(a.isNonBlocking() ? "nba" : "assign", s);
      nodes[i].add(expr(a.left(), ctx));
      nodes[i].add(a.op ? compound(a.right(), a, ctx) : expr(a.right(), ctx));
      return i;
    }
    if (e.kind == K::HierarchicalValue) {
      auto &v = e.as<HierarchicalValueExpression>().symbol;
      if (v.kind == SymbolKind::ModportPort) {
        auto &port = v.as<ModportPortSymbol>();
        if (port.explicitConnection && (port.direction == ArgumentDirection::In ||
                                        port.direction == ArgumentDirection::Out)) {
          auto i = make(port.direction == ArgumentDirection::In ? "view_expr" : "view_alias",
                        loc(port), port.getHierarchicalPath(), t);
          nodes[i].add(expr(*port.explicitConnection, ctx));
          return i;
        }
        if (port.direction == ArgumentDirection::InOut && port.internalSymbol &&
            port.internalSymbol->kind == SymbolKind::Net) {
          auto &net = port.internalSymbol->as<NetSymbol>();
          return make("view_io_" + std::string(netTag(net)), loc(port),
                      net.getHierarchicalPath(), t);
        }
        if (!port.internalSymbol ||
            (port.direction != ArgumentDirection::In && port.direction != ArgumentDirection::Out))
          throw Failure{s, "expected direct directional modport member"};
        auto i = make(port.direction == ArgumentDirection::In ? "view_in" : "view_out",
                      loc(port), port.internalSymbol->getHierarchicalPath(), t);
        return i;
      }
      if (v.kind == SymbolKind::Variable || v.kind == SymbolKind::Net)
        return mk("ref", v.getHierarchicalPath());
    }
    if (e.kind == K::NamedValue) {
      auto &v = e.as<NamedValueExpression>().symbol;
      if (auto it = locals.find(&v); it != locals.end())
        return mk("ref", it->second);
      if (v.kind == SymbolKind::Net ||
          (v.kind == SymbolKind::Variable && !ctx.findLocal(&v)))
        return mk("ref", v.getHierarchicalPath());
    }
    if (e.kind == K::BinaryOp) {
      auto &a = e.as<BinaryExpression>();
      // Keep controlling bits visible to the Rust observability check,
      // including operations that would fold to a known value.
      if (settled && (a.op == BinaryOperator::BinaryAnd ||
                      a.op == BinaryOperator::BinaryOr)) {
        auto i = mk("binary", toString(a.op));
        nodes[i].add(expr(a.left(), ctx));
        nodes[i].add(expr(a.right(), ctx));
        return i;
      }
      if (a.op == BinaryOperator::WildcardEquality ||
          a.op == BinaryOperator::WildcardInequality) {
        auto i = mk("wild", toString(a.op));
        nodes[i].add(expr(a.left(), ctx));
        nodes[i].add(pattern(a.right(), ctx, false));
        return i;
      }
    }
    if (e.kind == K::Inside) {
      auto &a = e.as<InsideExpression>();
      if (!a.left().type->isIntegral())
        throw Failure{s, "expected integral inside operand"};
      auto i = mk("inside");
      nodes[i].add(expr(a.left(), ctx));
      for (auto item : a.rangeList()) {
        if (auto range = item->as_if<ValueRangeExpression>()) {
          if (range->rangeKind != ValueRangeKind::Simple)
            throw Failure{item->sourceRange, "inside range tolerance"};
          auto bounds = make("inside_range", item->sourceRange);
          nodes[i].add(bounds);
          for (auto bound : {&range->left(), &range->right()}) {
            if (bound->unwrapImplicitConversions().kind == K::UnboundedLiteral)
              nodes[bounds].add(make("unbounded", bound->sourceRange));
            else if (bound->type->isIntegral())
              nodes[bounds].add(expr(*bound, ctx));
            else
              throw Failure{bound->sourceRange, "expected integral inside bound"};
          }
        } else {
          if (!item->type->isIntegral())
            throw Failure{item->sourceRange, "expected integral inside member"};
          nodes[i].add(pattern(*item, ctx, false));
        }
      }
      return i;
    }
    // Slang has already propagated the context width and signedness.
    if (t->isIntegral() && e.kind != K::EmptyArgument) {
      auto val = e.eval(ctx);
      if (val.isInteger()) {
        auto &x = val.integer();
        // Defer the literal diagnostic until all genuine pattern sites
        // are known. Other unknown results remain unsupported in Rust.
        if (settled && x.hasUnknown() && e.kind == K::IntegerLiteral &&
            x.getBitWidth() <= 65536) {
          std::string bits;
          for (int32_t j = x.getBitWidth(); j--;) {
            auto b = x[j];
            bits += b.isUnknown() ? '?' : bool(b) ? '1' : '0';
          }
          masks.push_back(s);
          return mk("four_state", bits);
        }
        if (x.hasUnknown())
          return mk("unknown", "constant");
        if (x.getBitWidth() > 65536)
          throw Failure{s, "oversized constant"};
        std::string bits;
        for (int32_t i = x.getBitWidth(); i--;)
          bits += bool(x[i]) ? '1' : '0';
        return mk("bits", bits);
      }
    }
    switch (e.kind) {
    case K::Call: {
      auto &call = e.as<CallExpression>();
      if (!call.isSystemCall())
        return subroutine(call, ctx);
      auto name = call.getSubroutineName();
      if ((name != "$signed" && name != "$unsigned") ||
          call.arguments().size() != 1)
        throw Failure{s, "unsupported call"};
      auto i = mk("cast", name);
      nodes[i].add(expr(*call.arguments()[0], ctx));
      return i;
    }
    case K::Conversion: {
      auto &a = e.as<ConversionExpression>();
      if (a.conversionKind == ConversionKind::StreamingConcat && t->isIntegral() &&
          a.operand().kind == K::Streaming) {
        auto i = mk("stream_cast");
        nodes[i].add(expr(a.operand(), ctx));
        return i;
      }
      if (!a.isImplicit() && (a.conversionKind != ConversionKind::Explicit ||
                              !a.operand().type->isIntegral() || !t->isIntegral()))
        throw Failure{s, "unsupported explicit cast"};
      auto i = mk("convert", toString(a.conversionKind));
      nodes[i].add(expr(a.operand(), ctx));
      return i;
    }
    case K::UnaryOp: {
      auto &a = e.as<UnaryExpression>();
      auto i = mk("unary", toString(a.op));
      nodes[i].add(expr(a.operand(), ctx));
      return i;
    }
    case K::BinaryOp: {
      auto &a = e.as<BinaryExpression>();
      auto i = mk("binary", toString(a.op));
      nodes[i].add(expr(a.left(), ctx));
      nodes[i].add(expr(a.right(), ctx));
      return i;
    }
    case K::ConditionalOp: {
      auto &a = e.as<ConditionalExpression>();
      if (a.conditions.size() != 1 || a.conditions[0].pattern)
        throw Failure{s, "pattern"};
      auto i = mk("choose");
      nodes[i].add(expr(*a.conditions[0].expr, ctx));
      nodes[i].add(expr(a.left(), ctx));
      nodes[i].add(expr(a.right(), ctx));
      return i;
    }
    case K::MemberAccess: {
      auto &a = e.as<MemberAccessExpression>();
      if (!a.value().type->isIntegral() || a.member.kind != SymbolKind::Field)
        throw Failure{s, "expected packed field"};
      auto &field = a.member.as<FieldSymbol>();
      if (field.bitOffset + t->getBitWidth() > a.value().type->getBitWidth())
        throw Failure{s, "invalid packed field range"};
      auto i = mk("field", field.name);
      nodes[i].fieldOffset = uint32_t(field.bitOffset);
      nodes[i].add(expr(a.value(), ctx));
      return i;
    }
    case K::SimpleAssignmentPattern:
    case K::StructuredAssignmentPattern:
    case K::ReplicatedAssignmentPattern: {
      bool repeated = e.kind == K::ReplicatedAssignmentPattern;
      if (repeated && !t->isUnpackedArray())
        throw Failure{s, "replicated packed assignment pattern"};
      // make() records fixed bounds and checks the packed leaf type.
      auto i = mk(repeated ? "array_repeat" : "pattern");
      auto parts = static_cast<const AssignmentPatternExpressionBase &>(e).elements();
      // Slang enumerates keyed array setters (including defaults) by
      // increasing index. Positional lists already follow declaration order.
      if (e.kind == K::StructuredAssignmentPattern && t->isUnpackedArray() &&
          t->getFixedRange().left > t->getFixedRange().right) {
        for (auto it = parts.rbegin(); it != parts.rend(); ++it)
          nodes[i].add(expr(**it, ctx));
      } else {
        for (auto part : parts)
          nodes[i].add(expr(*part, ctx));
      }
      return i;
    }
    case K::Streaming: {
      auto &stream = e.as<StreamingConcatenationExpression>();
      auto width = stream.getBitstreamWidth();
      if (!stream.isFixedSize() || !width || width > 65536)
        throw Failure{s, "expected fixed stream of 1 to 65536 bits"};
      // A streaming expression itself has void type. Its resolved width
      // and block size are sufficient for Rust to construct the permutation.
      auto i = make("stream", s, std::to_string(stream.getSliceSize()));
      nodes[i].width = uint32_t(width);
      for (auto &item : stream.streams()) {
        if (item.withExpr || (!item.operand->type->isIntegral() &&
                              item.operand->kind != K::Streaming))
          throw Failure{s, "expected packed stream operand without with clause"};
        nodes[i].add(expr(*item.operand, ctx));
      }
      return i;
    }
    case K::Concatenation: {
      auto i = mk("concat");
      for (auto op : e.as<ConcatenationExpression>().operands()) {
        // A zero-count replication is a legal empty member of a larger
        // concatenation. Slang gives it void type, which has no RTL bits.
        if (op->kind == K::Replication && op->type->isVoid()) {
          auto count = op->as<ReplicationExpression>().count().eval(ctx);
          if (count.isInteger() && count.integer() == 0)
            continue;
        }
        nodes[i].add(expr(*op, ctx));
      }
      return i;
    }
    case K::Replication: {
      auto i = mk("repeat");
      nodes[i].add(expr(e.as<ReplicationExpression>().concat(), ctx));
      return i;
    }
    case K::ElementSelect: {
      auto &a = e.as<ElementSelectExpression>();
      auto i = mk("index");
      nodes[i].add(expr(a.value(), ctx));
      nodes[i].add(expr(a.selector(), ctx));
      return i;
    }
    case K::RangeSelect: {
      auto &a = e.as<RangeSelectExpression>();
      auto i = mk("range", toString(a.getSelectionKind()));
      nodes[i].add(expr(a.value(), ctx));
      nodes[i].add(expr(a.left(), ctx));
      nodes[i].add(expr(a.right(), ctx));
      return i;
    }
    default:
      throw Failure{s, "expression " + std::string(toString(e.kind))};
    }
  }
  // A parameter-disabled loader has no time-zero behavior. Only unwrap
  // a lone sequential statement with a pure, known-false comparison.
  static bool inactiveInitial(const Statement &st, EvalContext &ctx) {
    const Statement *body = &st;
    while (body->kind == StatementKind::Block &&
           body->as<BlockStatement>().blockKind == StatementBlockKind::Sequential)
      body = &body->as<BlockStatement>().body;
    if (body->kind != StatementKind::Conditional)
      return false;
    auto &branch = body->as<ConditionalStatement>();
    if (branch.ifFalse || branch.conditions.size() != 1 ||
        branch.conditions[0].pattern)
      return false;
    auto &test = *branch.conditions[0].expr;
    if (test.kind != ExpressionKind::BinaryOp)
      return false;
    auto &op = test.as<BinaryExpression>();
    auto constant = [](const Expression &expr) {
      auto *e = &expr;
      while (e->kind == ExpressionKind::Conversion)
        e = &e->as<ConversionExpression>().operand();
      return e->kind == ExpressionKind::StringLiteral ||
             e->kind == ExpressionKind::IntegerLiteral ||
             (e->kind == ExpressionKind::NamedValue &&
              e->as<NamedValueExpression>().symbol.kind == SymbolKind::Parameter);
    };
    if ((op.op != BinaryOperator::Equality && op.op != BinaryOperator::Inequality) ||
        !constant(op.left()) || !constant(op.right()))
      return false;
    auto value = test.eval(ctx);
    return value.isInteger() && !value.integer().hasUnknown() && !value.isTrue();
  }

  size_t stmt(const Statement &st, EvalContext &ctx) {
    using K = StatementKind;
    auto s = st.sourceRange;
    Frame frame(depth, s);
    switch (st.kind) {
    case K::Empty:
      return make("empty", s);
    case K::Block: {
      auto &b = st.as<BlockStatement>();
      if (b.blockKind != StatementBlockKind::Sequential)
        throw Failure{s, "parallel block"};
      return stmt(b.body, ctx);
    }
    case K::List: {
      auto i = make("block", s);
      auto list = st.as<StatementList>().list;
      for (size_t j = 0; j < list.size(); ++j) {
        auto child = list[j];
        if (child->kind == K::VariableDeclaration && j + 1 < list.size() &&
            list[j + 1]->kind == K::ForLoop) {
          auto vars = list[j + 1]->as<ForLoopStatement>().loopVars;
          if (vars.size() == 1 &&
              vars[0] == &child->as<VariableDeclStatement>().symbol)
            continue;
        }
        nodes[i].add(stmt(*child, ctx));
      }
      return i;
    }
    case K::VariableDeclaration: {
      auto &v = st.as<VariableDeclStatement>().symbol;
      if ((!activeCalls.empty() && v.lifetime != VariableLifetime::Automatic) ||
          !v.getType().isIntegral() ||
          (v.getInitializer() && v.lifetime != VariableLifetime::Automatic))
        throw Failure{s, "expected packed local without static initializer"};
      auto name = "$local$" + std::to_string(nodes.size());
      locals[&v] = name;
      auto i = make("local", s, name, &v.getType());
      if (auto init = v.getInitializer())
        nodes[i].add(expr(*init, ctx));
      return i;
    }
    case K::Return: {
      auto i = make("return", s);
      if (auto value = st.as<ReturnStatement>().expr)
        nodes[i].add(expr(*value, ctx));
      return i;
    }
    case K::Break:
      return make("break", s);
    case K::Continue:
      return make("continue", s);
    case K::RepeatLoop: {
      auto &r = st.as<RepeatLoopStatement>();
      auto count = r.count.eval(ctx);
      if (!count.isInteger() || !count.integer().as<int64_t>())
        throw Failure{s, "repeat count"};
      auto i = make("loop", s);
      for (auto left = *count.integer().as<int64_t>(); left > 0; --left) {
        if (++expansions > 16384)
          throw Failure{s, "expansion limit"};
        nodes[i].add(stmt(r.body, ctx));
      }
      return i;
    }
    case K::ForeachLoop: {
      auto &f = st.as<ForeachLoopStatement>();
      auto i = make("loop", s);
      auto expand = [&](auto &self, size_t dim) -> void {
        Frame frame(depth, s);
        if (dim == f.loopDims.size()) {
          nodes[i].add(stmt(f.body, ctx));
          return;
        }
        auto &d = f.loopDims[dim];
        if (!d.loopVar)
          return self(self, dim + 1);
        if (!d.range)
          throw Failure{s, "dynamic foreach bound"};
        for (auto j = d.range->left;; j += d.range->left <= d.range->right ? 1 : -1) {
          if (++expansions > 16384)
            throw Failure{s, "expansion limit"};
          ctx.createLocal(d.loopVar, SVInt(32, uint32_t(j), true));
          self(self, dim + 1);
          ctx.deleteLocal(d.loopVar);
          if (j == d.range->right)
            break;
        }
      };
      expand(expand, 0);
      return i;
    }
    case K::ForLoop: {
      auto &f = st.as<ForLoopStatement>();
      if (f.loopVars.size() != 1 || !f.stopExpr || f.steps.size() != 1 ||
          !f.loopVars[0]->getInitializer())
        throw Failure{s, "for loop form"};
      auto init = f.loopVars[0]->getInitializer()->eval(ctx);
      if (!init.isInteger() || init.integer().hasUnknown())
        throw Failure{s, "for initializer"};
      ctx.createLocal(f.loopVars[0], init);
      auto i = make("loop", s);
      for (;;) {
        auto test = f.stopExpr->eval(ctx);
        if (!test.isInteger() || test.integer().hasUnknown())
          throw Failure{s, "loop bound"};
        if (!test.isTrue())
          break;
        if (++expansions > 16384)
          throw Failure{s, "expansion limit"};
        nodes[i].add(stmt(f.body, ctx));
        if (!f.steps[0]->eval(ctx))
          throw Failure{s, "loop step"};
      }
      ctx.deleteLocal(f.loopVars[0]);
      return i;
    }
    case K::ExpressionStatement: {
      auto &a = st.as<ExpressionStatement>().expr;
      if (a.kind == ExpressionKind::Call) {
        auto &call = a.as<CallExpression>();
        if (!call.isSystemCall() && call.getSubroutineKind() == SubroutineKind::Task)
          return subroutine(call, ctx);
      }
      if (a.kind != ExpressionKind::Assignment)
        throw Failure{s, "expected assignment"};
      return expr(a, ctx);
    }
    case K::Conditional: {
      auto &c = st.as<ConditionalStatement>();
      if (c.conditions.size() != 1 || c.conditions[0].pattern)
        throw Failure{s, "if pattern"};
      auto i = make("if", s, toString(c.check));
      nodes[i].add(expr(*c.conditions[0].expr, ctx));
      nodes[i].add(stmt(c.ifTrue, ctx));
      if (c.ifFalse)
        nodes[i].add(stmt(*c.ifFalse, ctx));
      return i;
    }
    case K::Case: {
      auto &c = st.as<CaseStatement>();
      // With X/Z literals excluded, integral casez and casex labels
      // have the same matching rule as ordinary two-state case.
      auto i = make("case", s, toString(c.check));
      nodes[i].add(expr(c.expr, ctx));
      for (auto &a : c.items) {
        auto arm = make("arm", a.stmt->sourceRange);
        nodes[i].add(arm);
        nodes[arm].add(stmt(*a.stmt, ctx));
        for (auto p : a.expressions) {
          if (p->kind != ExpressionKind::ValueRange) {
            nodes[arm].add(c.condition == CaseStatementCondition::WildcardJustZ
                               ? pattern(*p, ctx, true)
                               : expr(*p, ctx));
            continue;
          }
          auto &range = p->as<ValueRangeExpression>();
          if (range.rangeKind != ValueRangeKind::Simple)
            throw Failure{p->sourceRange, "case range tolerance"};
          auto bounds = make("case_range", p->sourceRange);
          nodes[arm].add(bounds);
          nodes[bounds].add(expr(range.left(), ctx));
          nodes[bounds].add(expr(range.right(), ctx));
        }
      }
      if (c.defaultCase)
        nodes[i].add(stmt(*c.defaultCase, ctx));
      return i;
    }
    default:
      throw Failure{s, "statement " + std::string(toString(st.kind))};
    }
  }
  void event(Node &n, const TimingControl &t, EvalContext &ctx) {
    if (t.kind == TimingControlKind::EventList) {
      for (auto ev : t.as<EventListControl>().events)
        event(n, *ev, ctx);
      return;
    }
    if (t.kind != TimingControlKind::SignalEvent)
      throw Failure{t.sourceRange, "event form"};
    auto &a = t.as<SignalEventControl>();
    if (a.iffCondition ||
        !(a.edge == EdgeKind::PosEdge || a.edge == EdgeKind::NegEdge))
      throw Failure{t.sourceRange, "event guard"};
    auto i = make("event", t.sourceRange, toString(a.edge));
    n.add(i);
    nodes[i].add(expr(a.expr, ctx));
  }
  void structural(Node &n, const Symbol &m, EvalContext &ctx) {
    auto s = loc(m);
    if (++expansions > 16384)
      throw Failure{s, "expansion limit"};
    if (m.kind == SymbolKind::InstanceArray) {
      Frame frame(depth, s);
      for (auto element : m.as<InstanceArraySymbol>().elements)
        structural(n, *element, ctx);
    } else if (m.kind == SymbolKind::PrimitiveInstance) {
      auto &gate = m.as<PrimitiveInstanceSymbol>();
      drive(gate, ctx);
      auto i = make("gate", s, gate.primitiveType.name);
      for (auto arg : gate.getPortConnections()) {
        if (arg->kind == ExpressionKind::Assignment)
          arg = &arg->as<AssignmentExpression>().left();
        nodes[i].add(expr(*arg, ctx));
      }
      n.add(i);
    } else {
      auto &inst = m.as<InstanceSymbol>();
      if (inst.isInterface()) {
        for (auto sym : inst.body.getPortList()) {
          if (sym->kind != SymbolKind::Port)
            throw Failure{s, "nested interface constructor port"};
          auto &p = sym->as<PortSymbol>();
          auto conn = inst.getPortConnection(p);
          auto e = conn ? conn->getExpression() : nullptr;
          if (!e || !p.internalSymbol || p.direction != ArgumentDirection::In)
            throw Failure{s, "expected bound interface constructor input"};
          auto i = make("assign", loc(p));
          nodes[i].add(make("ref", loc(p), p.internalSymbol->getHierarchicalPath(), &p.getType()));
          nodes[i].add(expr(*e, ctx));
          n.add(i);
        }
        members(n, inst.body);
      } else {
        n.add(instance(inst, false));
      }
    }
  }

  void members(Node &n, const Scope &scope) {
    Frame frame(depth, loc(scope.asSymbol()));
    if (depth > 33)
      throw Failure{loc(scope.asSymbol()), "hierarchy limit"};
    using K = SymbolKind;
    for (auto &m : scope.members()) {
      auto s = loc(m);
      EvalContext ctx(m);
      switch (m.kind) {
      case K::Port:
        break;
      // Name resolution, type substitution and constant calls are complete.
      // References still pass through expr() and the checked type exporter.
      case K::ExplicitImport:
      case K::WildcardImport:
        break;
      case K::TransparentMember:
        if (m.as<TransparentMemberSymbol>().wrapped.kind != K::EnumValue)
          throw Failure{s, "unsupported transparent member"};
        break;
      case K::EnumType:
      case K::TypeAlias:
      case K::TypeParameter:
      case K::Parameter:
      case K::Genvar:
      case K::StatementBlock:
        break;
      case K::Subroutine:
        // Export each reachable body with fresh formal and local identities.
        break;
      case K::GenerateBlockArray:
        for (auto block : m.as<GenerateBlockArraySymbol>().entries) {
          if (++expansions > 16384)
            throw Failure{s, "expansion limit"};
          members(n, *block);
        }
        break;
      case K::GenerateBlock:
        if (!m.as<GenerateBlockSymbol>().isUninstantiated) {
          if (++expansions > 16384)
            throw Failure{s, "expansion limit"};
          members(n, m.as<GenerateBlockSymbol>());
        }
        break;
      case K::Modport:
      case K::InterfacePort:
        break;
      case K::InstanceArray:
      case K::PrimitiveInstance:
      case K::Instance:
        structural(n, m, ctx);
        break;
      case K::Net:
      case K::Variable: {
        auto tag = m.kind == K::Net ? netTag(m.as<NetSymbol>()) : "var";
        auto &v = m.as<ValueSymbol>();
        auto i = make(tag, s, m.getHierarchicalPath(), &v.getType());
        n.add(i);
        if (auto a = v.getInitializer())
          nodes[i].add(expr(*a, ctx));
        break;
      }
      case K::ContinuousAssign: {
        auto &a = m.as<ContinuousAssignSymbol>();
        drive(a, ctx);
        n.add(expr(a.getAssignment(), ctx));
        break;
      }
      case K::ProceduralBlock: {
        if (settled)
          throw Failure{s, "settled mode requires structural combinational RTL"};
        auto &p = m.as<ProceduralBlockSymbol>();
        if (p.procedureKind == ProceduralBlockKind::Initial) {
          if (inactiveInitial(p.getBody(), ctx))
            break;
          auto &st = p.getBody();
          if (st.kind != StatementKind::ExpressionStatement)
            throw Failure{s, "initial block"};
          auto &e = st.as<ExpressionStatement>().expr;
          if (e.kind != ExpressionKind::Call)
            throw Failure{s, "unsupported procedural block"};
          auto &call = e.as<CallExpression>();
          auto args = call.arguments();
          if (!call.isSystemCall() || call.getSubroutineName() != "$readmemh" ||
              args.size() != 2 || args[0]->kind != ExpressionKind::StringLiteral)
            throw Failure{s, "expected literal ROM image"};
          auto id = make("rom", s, args[0]->as<StringLiteral>().getValue());
          auto dst = args[1];
          if (dst->kind == ExpressionKind::Assignment)
            dst = &dst->as<AssignmentExpression>().left();
          nodes[id].add(expr(*dst, ctx));
          n.add(id);
          break;
        }
        if (p.procedureKind != ProceduralBlockKind::Always &&
            p.procedureKind != ProceduralBlockKind::AlwaysComb &&
            p.procedureKind != ProceduralBlockKind::AlwaysLatch &&
            p.procedureKind != ProceduralBlockKind::AlwaysFF)
          throw Failure{s, "unsupported procedural block"};
        auto body = &p.getBody();
        auto i = make("process", s, toString(p.procedureKind));
        n.add(i);
        if (body->kind == StatementKind::Timed) {
          auto &t = body->as<TimedStatement>();
          if (t.timing.kind == TimingControlKind::ImplicitEvent)
            nodes[i].text = "Wildcard";
          else
            event(nodes[i], t.timing, ctx);
          body = &t.stmt;
        }
        ctx.pushEmptyFrame();
        nodes[i].add(stmt(*body, ctx));
        ctx.popFrame();
        locals.clear();
        break;
      }
      default:
        throw Failure{s, "symbol " + std::string(toString(m.kind))};
      }
    }
  }
  size_t instance(const InstanceSymbol &inst, bool top) {
    auto s = loc(inst);
    auto i = make("instance", s, inst.getHierarchicalPath());
    auto &n = nodes[i];
    n.add(make("module", s, inst.getDefinition().name));
    for (auto sym : inst.body.getPortList()) {
      if (sym->kind == SymbolKind::InterfacePort) {
        if (top || sym->as<InterfacePortSymbol>().modport.empty())
          throw Failure{loc(*sym), "expected bound interface modport"};
        continue;
      }
      if (sym->kind != SymbolKind::Port)
        throw Failure{loc(*sym), "port form"};
      auto &p = sym->as<PortSymbol>();
      if (!p.internalSymbol || p.hasInitializer() || p.name != p.internalSymbol->name ||
          (p.direction != ArgumentDirection::In &&
           p.direction != ArgumentDirection::Out &&
           (top || p.direction != ArgumentDirection::InOut)))
        throw Failure{loc(p), "port form"};
      auto port = make(p.direction == ArgumentDirection::In ? "in" :
                       p.direction == ArgumentDirection::Out ? "out" : "inout",
                       loc(p), p.internalSymbol->getHierarchicalPath());
      if (!top) {
        auto conn = inst.getPortConnection(p);
        auto e = conn ? conn->getExpression() : nullptr;
        if (!e && p.direction == ArgumentDirection::Out)
          continue;
        if (!e)
          throw Failure{s, "unconnected input port"};
        EvalContext ctx(inst);
        if (p.direction != ArgumentDirection::In) {
          if (e->kind == ExpressionKind::Assignment)
            e = &e->as<AssignmentExpression>().left();
          else if (e->kind != ExpressionKind::NamedValue &&
                   e->kind != ExpressionKind::HierarchicalValue)
            throw Failure{s, "output binding"};
        }
        nodes[port].add(expr(*e, ctx));
      }
      n.add(port);
    }
    members(n, inst.body);
    return i;
  }
};

// The parser supplies full statement boundaries after macro expansion. Check
// all units before accepting names, since even a bare name can call a function.
void inspectGuards(Snapshot &out, const std::vector<std::shared_ptr<syntax::SyntaxTree>> &trees) {
  using K = syntax::SyntaxKind;
  std::vector<const syntax::SyntaxNode *> todo, candidates;
  std::unordered_set<std::string> callable;
  for (auto &tree : trees) {
    for (auto &d : tree->diagnostics())
      if (d.isError())
        return;
    todo.push_back(&tree->root());
  }
  while (!todo.empty()) {
    auto node = todo.back();
    todo.pop_back();
    if (auto proto = node->as_if<syntax::FunctionPrototypeSyntax>())
      callable.emplace(proto->name->getLastToken().valueText());
    if (auto let = node->as_if<syntax::LetDeclarationSyntax>())
      callable.emplace(let->identifier.valueText());
    if (node->kind == K::ImmediateAssertStatement || node->kind == K::ImmediateAssumeStatement ||
        node->kind == K::ConcurrentAssertionMember || node->kind == K::InitialBlock)
      candidates.push_back(node);
    for (size_t i = 0; i < node->getChildCount(); ++i)
      if (auto child = node->childNode(i))
        todo.push_back(child);
  }
  for (auto node : candidates) {
    auto range = node->sourceRange();
    if (!out.indices.contains(range.start().buffer().getId()) ||
        range.start().buffer() != range.end().buffer() || !diagnostic(*node, callable))
      continue;
    bool member = node->kind == K::InitialBlock || node->kind == K::ConcurrentAssertionMember;
    // Removing the sole member of a generate branch could capture its
    // successor. Only remove direct module and interface members.
    auto parent = node->parent;
    if (parent && parent->kind == K::SyntaxList)
      parent = parent->parent;
    if (member && (!parent || (parent->kind != K::ModuleDeclaration &&
                              parent->kind != K::InterfaceDeclaration)))
      continue;
    out.nodes.front().add(out.make(member ? "member" : "statement", range));
  }
}

} // namespace

extern "C" {
struct View {
  const char *tag, *text;
  size_t file, start, end;
  uint32_t width, sign, fieldOffset, unpacked;
  const int32_t *ranges;
  size_t len;
  const size_t *children;
  size_t count;
};
struct Project {
  const char *const *paths, *const *texts;
  size_t count;
  const char *const *includes;
  size_t includeCount;
  const char *const *defines;
  size_t defineCount;
  const char *const *parameters;
  size_t parameterCount;
  const char *top;
  bool singleUnit, sv2023, settled, inactiveOnly;
};
Snapshot *compile_sv(const Project *project) noexcept {
  try {
    auto &p = *project;
    SourceManager sm;
    auto out = std::make_unique<Snapshot>();
    out->sm = &sm;
    out->settled = p.settled;
    try {
      CompilationOptions opts;
      opts.maxInstanceDepth = 32;
      opts.maxGenerateSteps = 16384;
      if (*p.top)
        opts.topModules.emplace(p.top);
      parsing::PreprocessorOptions pp;
      parsing::LexerOptions lexer;
      parsing::ParserOptions parser;
      opts.languageVersion = pp.languageVersion = lexer.languageVersion =
          parser.languageVersion = p.sv2023 ? LanguageVersion::v1800_2023
                                           : LanguageVersion::v1800_2017;
      pp.maxIncludeDepth = 64;
      for (size_t i = 0; i < p.includeCount; ++i)
        pp.additionalIncludePaths.emplace_back(p.includes[i]);
      for (size_t i = 0; i < p.defineCount; ++i)
        pp.predefines.emplace_back(p.defines[i]);
      for (size_t i = 0; i < p.parameterCount; ++i)
        opts.paramOverrides.emplace_back(p.parameters[i]);
      Bag options{opts, pp, lexer, parser};
      Compilation compilation(options);
      std::vector<SourceBuffer> buffers;
      for (size_t i = 0; i < p.count; ++i) {
        auto buf = sm.assignText(p.paths[i], p.texts[i]);
        out->fileIndex(buf.id);
        buffers.push_back(buf);
      }
      auto parse = [&]() {
        std::vector<std::shared_ptr<syntax::SyntaxTree>> trees;
        if (p.singleUnit)
          trees.push_back(syntax::SyntaxTree::fromBuffers(buffers, sm, options));
        else
          for (auto &buf : buffers)
            trees.push_back(syntax::SyntaxTree::fromBuffer(buf, sm, options));
        return trees;
      };
      if (p.inactiveOnly) {
        out->make("inactive", {});
        auto scan = [&](std::span<const SourceBuffer> unit) {
          using namespace parsing;
          BumpAllocator alloc;
          Diagnostics diagnostics;
          Preprocessor pre(sm, alloc, diagnostics, options);
          for (auto it = unit.rbegin(); it != unit.rend(); ++it)
            pre.pushSource(*it);
          Token token;
          do {
            token = pre.next();
            // Slang attaches skipped tokens to the opening branch. Leading
            // and trailing comments belong to the interval between directives.
            SourceLocation start;
            for (auto trivia : token.trivia()) {
              auto node = trivia.syntax();
              if (!node || trivia.kind != TriviaKind::Directive)
                continue;
              auto cond = node->as_if<syntax::ConditionalBranchDirectiveSyntax>();
              auto other = node->as_if<syntax::UnconditionalBranchDirectiveSyntax>();
              if (!cond && !other)
                continue;
              auto directive = cond ? cond->directive : other->directive;
              auto end = directive.location();
              if (start && start.buffer() == end.buffer() && start.offset() < end.offset())
                out->nodes.front().add(out->make("skipped", {start, end}));
              start = {};
              auto &disabled = cond ? cond->disabledTokens : other->disabledTokens;
              if (!disabled.empty() && out->indices.contains(end.buffer().getId()))
                start = cond ? cond->expr->sourceRange().end() : directive.range().end();
            }
          } while (token.kind != TokenKind::EndOfFile);
        };
        if (p.singleUnit)
          scan(buffers);
        else
          for (auto &buf : buffers)
            scan({&buf, 1});
        // Only pay for a syntax pass on potential assertion guards.
        if (std::any_of(buffers.begin(), buffers.end(), [&](auto buf) {
              return sm.getSourceText(buf.id).find("// pragma translate_off") != std::string_view::npos;
            })) {
          inspectGuards(*out, parse());
        }
        out->sm = nullptr;
        return out.release();
      }
      auto trees = parse();
      for (auto &tree : trees)
        compilation.addSyntaxTree(tree);
      auto &root = compilation.getRoot();
      auto &diags = compilation.getAllDiagnostics();
      for (auto &d : diags)
        if (d.isError()) {
          out->make("error", {d.location, d.location},
                    DiagnosticEngine::reportAll(sm, diags));
          break;
        }
      if (out->nodes.empty()) {
        if (root.topInstances.size() != 1)
          throw Failure{{}, "expected one top"};

        auto &top = *root.topInstances[0];
        // Slang can silently ignore unknown command-line parameters. Verify
        // each one against the selected instance before exporting hardware.
        for (auto &arg : opts.paramOverrides) {
          auto name = arg.substr(0, arg.find('='));
          bool applied = false;
          for (auto param : top.body.getParameters()) {
            if (param->symbol.name == name && !param->isLocalParam() &&
                param->symbol.kind == SymbolKind::Parameter) {
              auto &value = param->symbol.as<ParameterSymbol>();
              // Command-line overrides set the value directly, without the
              // initializer override flag. Check the coerced result instead.
              auto &resolved = value.getValue();
              applied = value.getType().isIntegral() && resolved.isInteger() &&
                        resolved.integer().as<int32_t>() ==
                            std::stoi(arg.substr(name.size() + 1));
              break;
            }
          }
          if (!applied)
            throw Failure{loc(top), "invalid top value parameter " + name};
        }
        out->instance(top, true);
        PackageReturns returns;
        for (auto &tree : trees)
          checkSyntax(*tree, out->masks, returns);
        returns.verify(trees);
      }
    } catch (const Failure &f) {
      out->nodes.clear();
      out->make("unsupported", f.range, f.message + out->context(f.range.start()));
    }
    out->sm = nullptr;
    return out.release();
  } catch (...) {
    return nullptr;
  }
}
bool get_file_sv(const Snapshot *p, size_t id, const char **name,
                 const char **data, size_t *len) noexcept {
  if (id >= p->files.size())
    return false;
  auto &[path, text] = p->files[id];
  *name = path.c_str();
  *data = text.data();
  *len = text.size();
  return true;
}
void free_sv(Snapshot *p) noexcept { delete p; }
bool get_sv(const Snapshot *p, size_t id, View *out) noexcept {
  if (!p || !out || id >= p->nodes.size())
    return false;
  auto &n = p->nodes[id];
  *out = {n.tag.c_str(),     n.text.c_str(), n.file, n.start,         n.end,
          n.width, n.sign, n.fieldOffset, n.unpacked, n.ranges.data(), n.ranges.size(),
          n.children.data(), n.children.size()};
  return true;
}
}

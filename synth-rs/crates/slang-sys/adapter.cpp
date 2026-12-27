// A compilation lives only during compile_sv. Copy resolved data, never
// expose a slang pointer through the C ABI.
#include "slang/ast/Compilation.h"
#include "slang/ast/EvalContext.h"
#include "slang/ast/TimingControl.h"
#include "slang/ast/expressions/AssignmentExpressions.h"
#include "slang/ast/expressions/CallExpression.h"
#include "slang/ast/expressions/ConversionExpression.h"
#include "slang/ast/expressions/MiscExpressions.h"
#include "slang/ast/expressions/OperatorExpressions.h"
#include "slang/ast/expressions/SelectExpressions.h"
#include "slang/ast/statements/ConditionalStatements.h"
#include "slang/ast/statements/LoopStatements.h"
#include "slang/ast/statements/MiscStatements.h"
#include "slang/ast/symbols/BlockSymbols.h"
#include "slang/ast/symbols/CompilationUnitSymbols.h"
#include "slang/ast/symbols/InstanceSymbols.h"
#include "slang/ast/symbols/MemberSymbols.h"
#include "slang/ast/symbols/PortSymbols.h"
#include "slang/ast/symbols/VariableSymbols.h"
#include "slang/ast/types/NetType.h"
#include "slang/ast/types/Type.h"
#include "slang/diagnostics/DiagnosticEngine.h"
#include "slang/syntax/SyntaxTree.h"
#include "slang/text/SourceManager.h"
#include <deque>
#include <memory>

using namespace slang;
using namespace slang::ast;
namespace {
struct Node {
  std::string tag, text;
  size_t start, end;
  uint32_t width = 0, sign = 0;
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
// A folded expression can mask a four-state literal. Reject it before
// copying constants, even if the final value happens to be two-state.
void checkSyntax(const syntax::SyntaxTree &tree, SourceManager &sm) {
  using namespace parsing;
  if (!tree.getIncludeDirectives().empty())
    throw Failure{tree.root().sourceRange(),
                  "includes require multiple source buffers"};
  std::vector<const syntax::SyntaxNode *> todo{&tree.root()};
  while (!todo.empty()) {
    auto node = todo.back();
    todo.pop_back();
    for (size_t i = 0; i < node->getChildCount(); i++) {
      if (auto child = node->childNode(i)) {
        todo.push_back(child);
        continue;
      }
      auto token = node->childToken(i);
      if (!token)
        continue;
      if (sm.isMacroLoc(token.location()))
        throw Failure{tree.root().sourceRange(), "macro expansion"};
      if ((token.kind == TokenKind::IntegerLiteral &&
           token.intValue().hasUnknown()) ||
          (token.kind == TokenKind::UnbasedUnsizedLiteral &&
           token.bitValue().isUnknown()))
        throw Failure{token.range(), "four-state literal"};
    }
  }
}
struct Snapshot {
  std::deque<Node> nodes;
  size_t expansions = 0;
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
  size_t make(std::string_view tag, SourceRange s, std::string_view text = {},
              const Type *t = nullptr) {
    if (nodes.size() >= 1000000)
      throw Failure{s, "record limit"};
    auto &n = nodes.emplace_back(std::string(tag), std::string(text),
                                 s.start().offset(), s.end().offset());
    if (t) {
      if (t->isUnpackedArray()) {
        if (t->isDynamicallySizedArray() || t->isAssociativeArray())
          throw Failure{s, "dynamic array"};
        n.sign = 2;
        auto r = t->getFixedRange();
        n.ranges = {r.left, r.right};
        t = t->getArrayElementType();
      }
      if (!t->isIntegral() || t->isStruct() || t->isUnion() || t->isEnum() ||
          t->getBitWidth() > 65536)
        throw Failure{s, "unsupported type"};
      n.width = t->getBitWidth();
      n.sign |= t->isSigned();
      while (t->isPackedArray()) {
        auto r = t->getFixedRange();
        n.ranges.insert(n.ranges.end(), {r.left, r.right});
        t = t->getArrayElementType();
      }
    }
    return nodes.size() - 1;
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
      if (a.timingControl || a.op)
        throw Failure{s, "timed or compound assignment"};
      auto i = make(a.isNonBlocking() ? "nba" : "assign", s);
      nodes[i].add(expr(a.left(), ctx));
      nodes[i].add(expr(a.right(), ctx));
      return i;
    }
    if (e.kind == K::NamedValue) {
      auto &v = e.as<NamedValueExpression>().symbol;
      if (v.kind == SymbolKind::Net ||
          (v.kind == SymbolKind::Variable && !ctx.findLocal(&v)))
        return mk("ref", v.getHierarchicalPath());
    }
    // Slang has already propagated the context width and signedness.
    if (t->isIntegral() && e.kind != K::EmptyArgument) {
      auto val = e.eval(ctx);
      if (val.isInteger()) {
        auto &x = val.integer();
        if (x.hasUnknown() || x.getBitWidth() > 65536)
          throw Failure{s, "unknown or oversized constant"};
        std::string bits;
        for (int32_t i = x.getBitWidth(); i--;)
          bits += bool(x[i]) ? '1' : '0';
        return mk("bits", bits);
      }
    }
    switch (e.kind) {
    case K::Call: {
      auto &call = e.as<CallExpression>();
      auto name = call.getSubroutineName();
      if (!call.isSystemCall() || (name != "$signed" && name != "$unsigned") ||
          call.arguments().size() != 1)
        throw Failure{s, "unsupported call"};
      auto i = mk("cast", name);
      nodes[i].add(expr(*call.arguments()[0], ctx));
      return i;
    }
    case K::Conversion: {
      auto &a = e.as<ConversionExpression>();
      if (!a.isImplicit())
        throw Failure{s, "explicit cast"};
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
    case K::ForLoop: {
      auto &f = st.as<ForLoopStatement>();
      if (f.loopVars.size() != 1 || !f.stopExpr || f.steps.size() != 1 ||
          !f.loopVars[0]->getInitializer())
        throw Failure{s, "for loop form"};
      auto init = f.loopVars[0]->getInitializer()->eval(ctx);
      if (!init.isInteger() || init.integer().hasUnknown())
        throw Failure{s, "for initializer"};
      ctx.pushEmptyFrame();
      ctx.createLocal(f.loopVars[0], init);
      auto i = make("block", s);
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
      ctx.popFrame();
      return i;
    }
    case K::ExpressionStatement: {
      auto &a = st.as<ExpressionStatement>().expr;
      if (a.kind != ExpressionKind::Assignment)
        throw Failure{s, "expected assignment"};
      return expr(a, ctx);
    }
    case K::Conditional: {
      auto &c = st.as<ConditionalStatement>();
      if (c.conditions.size() != 1 || c.conditions[0].pattern ||
          c.check != UniquePriorityCheck::None)
        throw Failure{s, "if pattern or qualifier"};
      auto i = make("if", s);
      nodes[i].add(expr(*c.conditions[0].expr, ctx));
      nodes[i].add(stmt(c.ifTrue, ctx));
      if (c.ifFalse)
        nodes[i].add(stmt(*c.ifFalse, ctx));
      return i;
    }
    case K::Case: {
      auto &c = st.as<CaseStatement>();
      if (c.condition != CaseStatementCondition::Normal ||
          c.check != UniquePriorityCheck::None)
        throw Failure{s, "case form"};
      auto i = make("case", s);
      nodes[i].add(expr(c.expr, ctx));
      for (auto &a : c.items) {
        auto arm = make("arm", a.stmt->sourceRange);
        nodes[i].add(arm);
        nodes[arm].add(stmt(*a.stmt, ctx));
        for (auto p : a.expressions)
          nodes[arm].add(expr(*p, ctx));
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
      case K::Parameter:
      case K::Genvar:
      case K::StatementBlock:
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
      case K::Instance:
        if (++expansions > 16384)
          throw Failure{s, "expansion limit"};
        n.add(instance(m.as<InstanceSymbol>(), false));
        break;
      case K::Net:
      case K::Variable: {
        if (m.kind == K::Net) {
          auto &net = m.as<NetSymbol>();
          if (net.netType.netKind != NetType::Wire || net.getDelay() ||
              net.getDriveStrength().first || net.isImplicit)
            throw Failure{s, "unsupported net"};
        }
        auto &v = m.as<ValueSymbol>();
        auto i = make(m.kind == K::Net ? "net" : "var", s,
                      m.getHierarchicalPath(), &v.getType());
        n.add(i);
        if (auto a = v.getInitializer())
          nodes[i].add(expr(*a, ctx));
        break;
      }
      case K::ContinuousAssign: {
        auto &a = m.as<ContinuousAssignSymbol>();
        if (a.getDelay() || a.getDriveStrength().first)
          throw Failure{s, "delay or strength"};
        n.add(expr(a.getAssignment(), ctx));
        break;
      }
      case K::ProceduralBlock: {
        auto &p = m.as<ProceduralBlockSymbol>();
        if (p.procedureKind != ProceduralBlockKind::Always &&
            p.procedureKind != ProceduralBlockKind::AlwaysComb &&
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
        nodes[i].add(stmt(*body, ctx));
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
      if (sym->kind != SymbolKind::Port)
        throw Failure{loc(*sym), "port form"};
      auto &p = sym->as<PortSymbol>();
      if (!p.internalSymbol || p.name != p.internalSymbol->name ||
          (p.direction != ArgumentDirection::In &&
           p.direction != ArgumentDirection::Out))
        throw Failure{loc(p), "port form"};
      auto port = make(p.direction == ArgumentDirection::In ? "in" : "out",
                       loc(p), p.internalSymbol->getHierarchicalPath());
      n.add(port);
      if (!top) {
        auto conn = inst.getPortConnection(p);
        auto e = conn ? conn->getExpression() : nullptr;
        if (!e)
          throw Failure{s, "unconnected port"};
        EvalContext ctx(inst);
        if (p.direction == ArgumentDirection::Out) {
          if (e->kind != ExpressionKind::Assignment)
            throw Failure{s, "output binding"};
          e = &e->as<AssignmentExpression>().left();
        }
        nodes[port].add(expr(*e, ctx));
      }
    }
    members(n, inst.body);
    return i;
  }
};
} // namespace
extern "C" {
struct View {
  const char *tag, *text;
  size_t start, end;
  uint32_t width, sign;
  const int32_t *ranges;
  size_t len;
  const size_t *children;
  size_t count;
};
Snapshot *compile_sv(const char *src, const char *top) noexcept {
  try {
    auto out = std::make_unique<Snapshot>();
    try {
      SourceManager sm;
      CompilationOptions opts;
      opts.maxInstanceDepth = 32;
      opts.maxGenerateSteps = 16384;
      if (*top)
        opts.topModules.emplace(top);
      Compilation compilation(Bag{opts});
      auto tree = syntax::SyntaxTree::fromText(src, sm);
      compilation.addSyntaxTree(tree);
      auto &root = compilation.getRoot();
      auto &diags = compilation.getAllDiagnostics();
      for (auto &d : diags)
        if (d.isError()) {
          out->make("error", {d.location, d.location},
                    DiagnosticEngine::reportAll(sm, diags));
          return out.release();
        }
      if (root.topInstances.size() != 1)
        throw Failure{{}, "expected one top"};
      checkSyntax(*tree, sm);
      out->instance(*root.topInstances[0], true);
    } catch (const Failure &f) {
      out->nodes.clear();
      out->make("unsupported", f.range, f.message);
    }
    return out.release();
  } catch (...) {
    return nullptr;
  }
}
void free_sv(Snapshot *p) noexcept { delete p; }
bool get_sv(const Snapshot *p, size_t id, View *out) noexcept {
  if (!p || !out || id >= p->nodes.size())
    return false;
  auto &n = p->nodes[id];
  *out = {n.tag.c_str(),     n.text.c_str(),   n.start,         n.end,
          n.width,           n.sign,           n.ranges.data(), n.ranges.size(),
          n.children.data(), n.children.size()};
  return true;
}
}

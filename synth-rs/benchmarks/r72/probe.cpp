// Standalone Linux CUDA driver probe. No toolkit or compiler linkage to synth-rs.
#include <algorithm>
#include <array>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <iterator>
#include <vector>

using Ptr = unsigned long long;
extern "C" {
int cuInit(unsigned);
int cuDeviceGet(int*, int);
int cuDeviceGetName(char*, int, int);
int cuDevicePrimaryCtxRetain(void**, int);
int cuCtxSetCurrent(void*);
int cuMemGetInfo_v2(size_t*, size_t*);
int cuModuleLoad(void**, const char*);
int cuModuleGetFunction(void**, void*, const char*);
int cuMemAlloc_v2(Ptr*, size_t);
int cuMemcpyHtoD_v2(Ptr, const void*, size_t);
int cuMemcpyDtoH_v2(void*, Ptr, size_t);
int cuLaunchKernel(void*, unsigned, unsigned, unsigned, unsigned, unsigned, unsigned,
                   unsigned, void*, void**, void**);
int cuCtxSynchronize();
int cuMemFree_v2(Ptr);
int cuModuleUnload(void*);
int cuDevicePrimaryCtxRelease_v2(int);
}

void check(int code, const char* call) {
    if (code) {
        std::cerr << call << " failed with CUDA code " << code << '\n';
        std::exit(1);
    }
}
#define CUDA(call) check((call), #call)

using Clock = std::chrono::steady_clock;
long ns(Clock::time_point from, Clock::time_point to) {
    return std::chrono::duration_cast<std::chrono::nanoseconds>(to - from).count();
}

struct Job { uint8_t left, right, lflags, rflags; };
static_assert(sizeof(Job) == 4);
using Word = uint16_t;

// Independent scalar oracle, one assignment at a time.
Word oracle(Job j) {
    Word result = 0;
    for (unsigned row = 0; row < 4; ++row) {
        auto bit = [row](unsigned truth, unsigned flags) {
            unsigned pos = flags & 3;
            unsigned index = pos ? (row >> (pos - 1)) & 1 : row;
            return ((truth >> index) & 1) ^ (flags >> 2);
        };
        result |= (bit(j.left, j.lflags) & bit(j.right, j.rflags)) << row;
    }
    return result;
}

// Tuned host control on the same ready jobs. Recompute every result on
// returned GPU data too. Neither comparison uses a cached answer vector.
__attribute__((noinline)) void cpu(const Job* jobs, Word* out, unsigned count) {
    static constexpr auto lut = [] {
        std::array<std::array<Word, 16>, 8> table{};
        for (unsigned f = 0; f < 8; ++f)
            for (unsigned t = 0; t < 16; ++t) {
                unsigned pos = f & 3;
                unsigned value = pos == 1 ? 10 : pos == 2 ? 12 : t;
                table[f][t] = value ^ ((f >> 2) * 15);
            }
        return table;
    }();
    for (unsigned i = 0; i < count; ++i) {
        Job j = jobs[i];
        out[i] = lut[j.lflags][j.left] & lut[j.rflags][j.right];
    }
}

int main(int argc, char** argv) {
    if (argc != 3) return 2;
    std::ifstream input(argv[2], std::ios::binary);
    std::vector<Job> jobs;
    Job j;
    while (input.read(reinterpret_cast<char*>(&j), sizeof j)) {
        auto valid = [](unsigned t, unsigned f) {
            return f < 8 && (f & 3) != 3 && ((f & 3) ? t == 2 : t < 16);
        };
        if (!valid(j.left, j.lflags) || !valid(j.right, j.rflags)) return 2;
        jobs.push_back(j);
    }
    if (!input.eof() || input.gcount() || jobs.empty() || jobs.size() > 1000000) return 2;
    const unsigned input_size = jobs.size();
    unsigned capacity = 1 << 20;
    jobs.reserve(capacity);
    while (jobs.size() < capacity) jobs.push_back(jobs[jobs.size() % input_size]);
    std::vector<Word> packed(capacity), expected(capacity), result(capacity);
    std::transform(jobs.begin(), jobs.end(), expected.begin(), oracle);

    int dev;
    char name[256]{};
    void *ctx, *module, *fn;
    Ptr src, dst;
    size_t free0, free1, total;
    const auto start = Clock::now();
    CUDA(cuInit(0));
    CUDA(cuDeviceGet(&dev, 0));
    CUDA(cuDeviceGetName(name, sizeof name, dev));
    CUDA(cuDevicePrimaryCtxRetain(&ctx, dev));
    CUDA(cuCtxSetCurrent(ctx));
    CUDA(cuMemGetInfo_v2(&free0, &total));
    CUDA(cuModuleLoad(&module, argv[1]));
    CUDA(cuModuleGetFunction(&fn, module, "merge"));
    CUDA(cuMemAlloc_v2(&src, 2 * capacity));
    CUDA(cuMemAlloc_v2(&dst, 2 * capacity));
    CUDA(cuCtxSynchronize());
    auto ready = Clock::now();
    auto compare = [&](unsigned n) {
        if (!std::equal(result.begin(), result.begin() + n, expected.begin())) {
            std::cerr << "truth mismatch\n";
            std::exit(1);
        }
    };
    unsigned n;
    void* params[] = {&src, &dst, &n};
    std::vector<unsigned> sizes = {input_size, 1, 32, 256, 1024, 4096, 16384, 65536, 262144, capacity};
    for (auto size : sizes) {
        n = size;
        for (int repeat = -1; repeat < 21; ++repeat) {
            auto a = Clock::now();
            cpu(jobs.data(), result.data(), n);
            auto b = Clock::now();
            compare(n);
            std::fill_n(result.begin(), n, Word(65535));
            auto c = Clock::now();
            for (unsigned i = 0; i < n; ++i) {
                Job x = jobs[i];
                packed[i] = x.left | (x.lflags << 4) | (x.right << 8) | (x.rflags << 12);
            }
            auto d = Clock::now();
            CUDA(cuMemcpyHtoD_v2(src, packed.data(), n * 2));
            auto e = Clock::now();
            CUDA(cuLaunchKernel(fn, (n + 255)/256, 1, 1, 256, 1, 1, 0, nullptr, params, nullptr));
            auto f = Clock::now();
            CUDA(cuCtxSynchronize());
            auto g = Clock::now();
            CUDA(cuMemcpyDtoH_v2(result.data(), dst, n * 2));
            auto h = Clock::now();
            cpu(jobs.data(), packed.data(), n);
            if (!std::equal(result.begin(), result.begin() + n, packed.begin())) return 3;
            auto end = Clock::now();
            compare(n);
            std::printf("%u %d %ld %ld %ld %ld %ld %ld %ld\n", n, repeat, ns(a,b), ns(c,d),
                        ns(d,e), ns(e,f), ns(f,g), ns(g,h), ns(h,end));
        }
    }
    CUDA(cuMemGetInfo_v2(&free1, &total));
    std::cout << "device " << ns(start,ready) << ' ' << 4*capacity << ' '
              << free0 << ' ' << free1 << ' ' << total << ' ' << name << '\n';
    CUDA(cuMemFree_v2(src));
    CUDA(cuMemFree_v2(dst));
    CUDA(cuModuleUnload(module));
    CUDA(cuDevicePrimaryCtxRelease_v2(dev));
}

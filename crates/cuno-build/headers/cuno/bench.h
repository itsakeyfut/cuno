/*
 * cuno's benchmark macros, for C11 and later and for C++17 and later.
 * See docs/en/specs/testing.md, "Benchmarks".
 *
 *     #include <cuno/bench.h>
 *
 *     cuno_bench("parse small") {
 *         struct input in = make_input(100);   // not measured
 *         cuno_bench_loop {
 *             cuno_bench_keep(parse(&in));     // measured
 *         }
 *         free_input(&in);
 *     }
 *
 * `cuno bench` builds each file directly in benches/ with this header and
 * its runtime (bench_main.c), and runs one benchmark per process.
 *
 * Names starting with cuno_bench_ or CUNO_BENCH_ are cuno's own; only the
 * cuno_ names documented in the spec are for use.
 */
#ifndef CUNO_BENCH_H
#define CUNO_BENCH_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* One registration, in static storage the benchmark's own macro places.
 * `next` is the runtime's. */
typedef struct cuno_bench_entry {
    const char *name;
    const char *file;
    int line;
    void (*run)(void);
    struct cuno_bench_entry *next;
} cuno_bench_entry;

void cuno_bench_register(cuno_bench_entry *entry);
/* Ends the sample running, if one is, and starts the next: how many times
 * the loop's body runs in it, or 0 once the benchmark has its samples. */
size_t cuno_bench_next(void);
/* The loop's body ran every time a sample asked: not left by `break`. */
void cuno_bench_ran(void);

/* What cuno_bench_keep stores into, so its value counts as used. */
extern volatile long long cuno_bench_sink_integer;
extern volatile double cuno_bench_sink_floating;
extern const volatile void *volatile cuno_bench_sink_pointer;

#ifdef __cplusplus
}
#endif

#define CUNO_BENCH_CAT2(a, b) a##b
#define CUNO_BENCH_CAT(a, b) CUNO_BENCH_CAT2(a, b)

/* Registration before main, as cuno/test.h's: a static object's initialiser
 * in C++, the constructor attribute for Clang and GCC, and the CRT's
 * initialiser section for the MSVC compiler, whose pointer the linker is
 * told to keep (/include) so that /GL and /LTCG do not drop it. A
 * benchmark executable holds one file of the user's, so the pointer's name
 * needs no part of its own for the file. Clang warns about __COUNTER__
 * under -Wpedantic, which cuno_bench turns off around itself. */
#if defined(__clang__)
#define CUNO_BENCH_COUNTER_QUIET                                                               \
    _Pragma("clang diagnostic push")                                                           \
    _Pragma("clang diagnostic ignored \"-Wunknown-warning-option\"")                           \
    _Pragma("clang diagnostic ignored \"-Wc2y-extensions\"")
#define CUNO_BENCH_COUNTER_LOUD _Pragma("clang diagnostic pop")
#else
#define CUNO_BENCH_COUNTER_QUIET
#define CUNO_BENCH_COUNTER_LOUD
#endif
#if defined(__cplusplus)
#define CUNO_BENCH_REGISTER(id, call)                                                          \
    static const int CUNO_BENCH_CAT(cuno_bench_registered_, id) = (call, 0);
#elif defined(_MSC_VER) && !defined(__clang__)
#pragma section(".CRT$XCU", read)
#if defined(_M_IX86)
#define CUNO_BENCH_SYMBOL_PREFIX "_"
#else
#define CUNO_BENCH_SYMBOL_PREFIX ""
#endif
#define CUNO_BENCH_STR2(x) #x
#define CUNO_BENCH_STR(x) CUNO_BENCH_STR2(x)
#define CUNO_BENCH_REGISTER(id, call)                                                          \
    static void CUNO_BENCH_CAT(cuno_bench_init_, id)(void) { call; }                           \
    __pragma(comment(linker, "/include:" CUNO_BENCH_SYMBOL_PREFIX CUNO_BENCH_STR(             \
                                 CUNO_BENCH_CAT(cuno_bench_initialiser_, id))))                \
    __declspec(allocate(".CRT$XCU")) void (*CUNO_BENCH_CAT(cuno_bench_initialiser_, id))(void) = \
        CUNO_BENCH_CAT(cuno_bench_init_, id);
#else
#define CUNO_BENCH_REGISTER(id, call)                                                          \
    __attribute__((constructor)) static void CUNO_BENCH_CAT(cuno_bench_init_, id)(void) { call; }
#endif

#if defined(__cplusplus)
#define CUNO_BENCH_NULL nullptr
#else
#define CUNO_BENCH_NULL NULL
#endif

#define cuno_bench(name)                                                                       \
    CUNO_BENCH_COUNTER_QUIET CUNO_BENCH_AT(name, __COUNTER__) CUNO_BENCH_COUNTER_LOUD
#define CUNO_BENCH_AT(name, id)                                                                \
    static void CUNO_BENCH_CAT(cuno_bench_body_, id)(void);                                    \
    static cuno_bench_entry CUNO_BENCH_CAT(cuno_bench_entry_, id) = {                          \
        name, __FILE__, __LINE__, CUNO_BENCH_CAT(cuno_bench_body_, id), CUNO_BENCH_NULL};      \
    CUNO_BENCH_REGISTER(id, cuno_bench_register(&CUNO_BENCH_CAT(cuno_bench_entry_, id)))       \
    static void CUNO_BENCH_CAT(cuno_bench_body_, id)(void)

/* The samples, then the iterations of each: the body runs as many times
 * as the runtime says, timed by it around the inner loop. The inner loop
 * tells the runtime when it ran out, so a `break` from it, which the outer
 * loop would otherwise go on from, is a benchmark that left its loop
 * rather than a sample of one iteration counted as many. */
#define cuno_bench_loop                                                                        \
    for (size_t cuno_bench_n_ = cuno_bench_next(); cuno_bench_n_ != 0;                         \
         cuno_bench_n_ = cuno_bench_next())                                                    \
        for (size_t cuno_bench_i_ = cuno_bench_n_;                                             \
             cuno_bench_i_ != 0 || (cuno_bench_ran(), 0); --cuno_bench_i_)

/* The value counts as used, so the optimiser keeps what computes it. GCC
 * and Clang (clang-cl included) are told so by an empty assembly statement
 * that reads it; MSVC, which has none for x64, by a store to a volatile
 * object, or in C++ by reading the object's first byte through a volatile
 * pointer after its address escapes. The macro takes `...`, so a value
 * written with a comma (`P{x, 1}`, a compound literal) is one argument. */
#if defined(__cplusplus)
#if defined(__GNUC__) || defined(__clang__)
#include <type_traits>
template <class T> inline void cuno_bench_keep_value(T const &value) {
#if defined(__clang__)
    asm volatile("" : : "r,m"(value) : "memory");
#else
    // GCC takes "r,m" as leave to copy the value first, all of it, inside
    // what is timed: what fits no register is read where it is.
    if constexpr (std::is_trivially_copyable_v<T> && sizeof(T) <= sizeof(void *)) {
        asm volatile("" : : "r,m"(value) : "memory");
    } else {
        asm volatile("" : : "m"(value) : "memory");
    }
#endif
}
#else
template <class T> inline void cuno_bench_keep_value(T const &value) {
    cuno_bench_sink_pointer = &value;
    (void)*reinterpret_cast<const volatile char *>(&value);
}
#endif
#define cuno_bench_keep(...) cuno_bench_keep_value(__VA_ARGS__)
#elif defined(__GNUC__) || defined(__clang__)
/* `((void)0, value)` makes an array a pointer and a bit-field its type, as
 * passing them to a function would, which `__typeof__` alone does not. */
#define cuno_bench_keep(...)                                                                   \
    do {                                                                                       \
        __typeof__(((void)0, (__VA_ARGS__))) cuno_bench_kept_ = (__VA_ARGS__);                 \
        __asm__ volatile("" : : "r,m"(cuno_bench_kept_) : "memory");                          \
    } while (0)
#else
/* MSVC's C: a function per kind of value, chosen by type, so that no
 * conversion an argument cannot take is ever written for it. A function
 * pointer is no data pointer to it: pass one converted to `uintptr_t`. */
static __inline void cuno_bench_keep_integer(long long value) { cuno_bench_sink_integer = value; }
static __inline void cuno_bench_keep_floating(double value) { cuno_bench_sink_floating = value; }
static __inline void cuno_bench_keep_long_double(long double value) {
    cuno_bench_sink_floating = (double)value;
}
static __inline void cuno_bench_keep_pointer(const volatile void *value) {
    cuno_bench_sink_pointer = value;
}
#define cuno_bench_keep(...)                                                                   \
    _Generic((__VA_ARGS__),                                                                    \
        float: cuno_bench_keep_floating,                                                       \
        double: cuno_bench_keep_floating,                                                      \
        long double: cuno_bench_keep_long_double,                                              \
        _Bool: cuno_bench_keep_integer,                                                        \
        char: cuno_bench_keep_integer,                                                         \
        signed char: cuno_bench_keep_integer,                                                  \
        unsigned char: cuno_bench_keep_integer,                                                \
        short: cuno_bench_keep_integer,                                                        \
        unsigned short: cuno_bench_keep_integer,                                               \
        int: cuno_bench_keep_integer,                                                          \
        unsigned int: cuno_bench_keep_integer,                                                 \
        long: cuno_bench_keep_integer,                                                         \
        unsigned long: cuno_bench_keep_integer,                                                \
        long long: cuno_bench_keep_integer,                                                    \
        unsigned long long: cuno_bench_keep_integer,                                           \
        default: cuno_bench_keep_pointer)(__VA_ARGS__)
#endif

#endif /* CUNO_BENCH_H */

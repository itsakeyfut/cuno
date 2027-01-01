/*
 * cuno's test macros, for C11 and later and for C++17 and later.
 * See docs/en/specs/testing.md, "Macro API (C / C++17)".
 *
 *     #include <cuno/test.h>
 *
 *     cuno_test("add works") {
 *         cuno_check_eq(add(1, 2), 3);     // goes on after a failure
 *         cuno_require_eq(add(0, 0), 0);   // ends the test on a failure
 *     }
 *
 * Without CUNO_TEST (a normal build), a test compiles to an unused inline
 * function and registers nothing, so the file builds as it would without
 * its tests.
 *
 * Names starting with cuno_test_ or CUNO_TEST_ are cuno's own; only the
 * cuno_ names documented in the spec are for use.
 */
#ifndef CUNO_TEST_H
#define CUNO_TEST_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The runtime's interface (test_main.c). */

enum { CUNO_TEST_SIGNED, CUNO_TEST_UNSIGNED, CUNO_TEST_FLOAT, CUNO_TEST_POINTER, CUNO_TEST_TEXT };
/* Room for one value as a failure shows it: text is cut at 256 units, each
 * written as up to ten characters (`\UXXXXXXXX`). */
enum { CUNO_TEST_SHOWN = 2800 };
/* A text's size when it is not known: its data ends at the first '\0'. */
#ifdef __cplusplus
#define CUNO_TEST_TEXT_ENDS static_cast<size_t>(-1)
#else
#define CUNO_TEST_TEXT_ENDS ((size_t)-1)
#endif
enum { CUNO_TEST_EQ, CUNO_TEST_NE, CUNO_TEST_LT, CUNO_TEST_LE, CUNO_TEST_GT, CUNO_TEST_GE };

typedef struct cuno_test_value {
    int kind;
    union {
        long long i;
        unsigned long long u;
        long double f;
        const volatile void *p;
        struct {
            /* The text's bytes, `width` bytes per unit: 1 for `char` and
             * `char8_t`, 2 or 4 for C++'s wider characters, negative for a
             * signed `wchar_t`, whose units compare as signed. */
            const char *data;
            size_t size;
            int width;
        } t;
    } as;
} cuno_test_value;

/* One registration, in static storage allocated by the test's macro, so
 * the runtime allocates nothing for it (testing.md, "Common rules"). The
 * runtime owns `next`. */
typedef struct cuno_test_entry {
    const char *name;
    const char *file;
    int line;
    void (*run)(void *);
    struct cuno_test_entry *next;
    /* Whether `--exact` selected it. The runtime sets it here, so that
     * selecting several tests allocates nothing. */
    int chosen;
} cuno_test_entry;

void cuno_test_register(cuno_test_entry *entry);
/* From here on the test passes when its process ends abnormally with
 * `text` in its standard error (testing.md, "Tests that expect a crash"). */
void cuno_test_expect_crash(const char *text);
void cuno_test_fail(const char *file, int line, const char *message, int fatal);
void cuno_test_values_failed(const char *file, int line, const char *what, const char *left,
                             const char *right, int fatal);
void cuno_test_info(const char *text);
void cuno_test_infof(const char *format, ...);
void cuno_test_skip(const char *reason);
/* A value is passed by pointer, never by value: passing or returning a union
 * holding a `long double` by value makes GCC note on Linux that its ABI
 * changed in GCC 4.4 (-Wpsabi), which no pragma silences. */
void cuno_test_format(const cuno_test_value *value, char *buffer, size_t size);
void cuno_test_compare(int op, const cuno_test_value *a, const cuno_test_value *b,
                       const char *expression, const char *file, int line, int fatal);
/* Ends the process unless a cuno test is running (testing.md, "Common
 * rules", "Calls outside a test"). */
void cuno_test_inside(const char *file, int line);
/* Comparison `op` failed for values cuno could not compare itself, shown
 * as `left` and `right`. */
void cuno_test_shown_failed(int op, const char *expression, const char *file, int line,
                            const char *left, const char *right, int fatal);
void cuno_test_approx(long double a, long double b, long double epsilon, const char *expression,
                      const char *file, int line, int fatal);
void cuno_test_truth(int value, int expected, const char *expression, const char *file,
                     int line, int fatal);

#ifdef __cplusplus
}
#endif

/* How a comparison treats its operands, chosen by the two sides' types
 * without any standard C++ header, which every test file would pay for
 * (docs/en/specs/testing.md, "Comparing and displaying values"): text is
 * compared by its characters, numbers, enums and pointers as the runtime
 * compares them, and any other type through its own operator. */
#ifdef __cplusplus
/* Values of a type cuno cannot show are shown through its operator<< where
 * <ostream> was included before this header; the markers are the standard
 * libraries' own (MSVC's, libstdc++'s, libc++'s, older and newer;
 * libstdc++ 16's <memory> brings std::ostream in through bits/ostream.h). */
#if defined(_OSTREAM_) || defined(__MSVC_OSTREAM_HPP) || defined(_GLIBCXX_OSTREAM) ||            \
    defined(_GLIBCXX_OSTREAM_H)
#define CUNO_TEST_SHOWS 1
/* libc++ without localization declares no std::streambuf. */
#elif (defined(_LIBCPP_OSTREAM) || defined(_LIBCPP___OSTREAM_BASIC_OSTREAM_H)) &&                \
    !defined(_LIBCPP_HAS_NO_LOCALIZATION) &&                                                   \
    (!defined(_LIBCPP_HAS_LOCALIZATION) || _LIBCPP_HAS_LOCALIZATION)
#define CUNO_TEST_SHOWS 1
#else
#define CUNO_TEST_SHOWS 0
#endif
#define CUNO_TEST_FROM(type, field, kind_)                                                     \
    inline void cuno_test_value_of(cuno_test_value *r, type v) {                               \
        r->kind = kind_;                                                                       \
        r->as.field = static_cast<decltype(r->as.field)>(v);                                   \
    }
CUNO_TEST_FROM(bool, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(char, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(signed char, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(unsigned char, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(short, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(unsigned short, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(int, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(unsigned int, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(long, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(unsigned long, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(long long, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(unsigned long long, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(float, f, CUNO_TEST_FLOAT)
CUNO_TEST_FROM(double, f, CUNO_TEST_FLOAT)
CUNO_TEST_FROM(long double, f, CUNO_TEST_FLOAT)
CUNO_TEST_FROM(const volatile void *, p, CUNO_TEST_POINTER)
inline void cuno_test_value_of(cuno_test_value *r, decltype(nullptr)) {
    cuno_test_value_of(r, static_cast<const volatile void *>(nullptr));
}
#undef CUNO_TEST_FROM
template <class T> T &&cuno_test_declval() noexcept;
template <class...> struct cuno_test_void {
    typedef void type;
};
/* Text: a char pointer or array (ending in '\0'), or a string type
 * (data(), size() and length(), as std::string and std::string_view have,
 * which a std::vector<char> does not). */
/* The character types text is made of, each with its own id (texts of two
 * ids are not compared) and its width in bytes; 0 for any other type. */
template <class C> struct cuno_test_char {
    static const int id = 0;
    static const int width = 0;
};
template <class C> struct cuno_test_char<const C> : cuno_test_char<C> {};
#define CUNO_TEST_CHAR(type, id_)                                                              \
    template <> struct cuno_test_char<type> {                                                  \
        static const int id = id_;                                                             \
        static const int width = static_cast<int>(sizeof(type));                               \
    };
CUNO_TEST_CHAR(char, 1)
#if defined(__cpp_char8_t)
CUNO_TEST_CHAR(char8_t, 2)
#endif
CUNO_TEST_CHAR(char16_t, 3)
CUNO_TEST_CHAR(char32_t, 4)
/* Left out where wchar_t is another name for unsigned short (MSVC's
 * /Zc:wchar_t-): otherwise every unsigned short pointer would be text. */
#if !defined(_MSC_VER) || defined(_NATIVE_WCHAR_T_DEFINED)
CUNO_TEST_CHAR(wchar_t, 5)
#endif
#undef CUNO_TEST_CHAR
/* The character type of a value's text: that of a pointer or an array
 * (ending in a zero), or of a string type's data() (with size() and
 * length(), as std::basic_string and std::basic_string_view have, which a
 * std::vector does not); void for anything else. */
template <class T, class = void> struct cuno_test_unit {
    typedef void type;
};
template <class C> struct cuno_test_unit<C *, void> {
    typedef C type;
};
template <class C, size_t N> struct cuno_test_unit<C[N], void> {
    typedef C type;
};
template <class T>
struct cuno_test_unit<
    T, typename cuno_test_void<decltype(cuno_test_declval<const T &>().data()),
                               decltype(cuno_test_declval<const T &>().size()),
                               decltype(cuno_test_declval<const T &>().length())>::type> {
    typedef typename cuno_test_unit<decltype(cuno_test_declval<const T &>().data())>::type type;
};
template <class T> struct cuno_test_is_text {
    static const bool value = cuno_test_char<typename cuno_test_unit<T>::type>::id != 0;
};
/* An array's length, 0 for anything else. */
template <class T> struct cuno_test_extent {
    static const size_t value = 0;
};
template <class C, size_t N> struct cuno_test_extent<C[N]> {
    static const size_t value = N;
};
/* How many units of `data` come before its first zero, at most `most`. */
template <class C> inline size_t cuno_test_units_in(const C *data, size_t most) {
    size_t n = 0;
    while (n < most && data[n] != C()) {
        n++;
    }
    return n;
}
template <class T> inline void cuno_test_text_of(cuno_test_value *r, const T &v) {
    typedef typename cuno_test_unit<T>::type unit;
    r->kind = CUNO_TEST_TEXT;
    /* `wchar_t` compares as C++ compares it, signed where it is signed
     * (Linux); `char` compares as unsigned, as std::char_traits<char>
     * does. */
    r->as.t.width = cuno_test_char<unit>::width *
                    (cuno_test_char<unit>::id == 5 && unit(-1) < unit(0) ? -1 : 1);
    if constexpr (__is_class(T)) {
        /* A string type is never treated as null: an empty one is ""
         * (a default std::string_view's data() is null). */
        size_t size = v.size();
        r->as.t.data = size == 0 ? "" : static_cast<const char *>(static_cast<const void *>(v.data()));
        r->as.t.size = size;
    } else if constexpr (cuno_test_extent<T>::value != 0) {
        /* An array is read to its first zero, never past its end. */
        const unit *data = v;
        r->as.t.data = static_cast<const char *>(static_cast<const void *>(data));
        r->as.t.size = cuno_test_units_in(data, cuno_test_extent<T>::value);
    } else {
        const unit *data = v;
        r->as.t.data = static_cast<const char *>(static_cast<const void *>(data));
        r->as.t.size = CUNO_TEST_TEXT_ENDS;
    }
}
/* A number, an enum or a pointer: the types cuno_test_value_of accepts. A
 * scoped enum is accepted too, as its underlying value. */
template <class T, class = void> struct cuno_test_is_number {
    static const bool value = __is_enum(T);
};
template <class T>
struct cuno_test_is_number<T, typename cuno_test_void<decltype(cuno_test_value_of(
                                  cuno_test_declval<cuno_test_value *>(),
                                  cuno_test_declval<const T &>()))>::type> {
    static const bool value = true;
};
template <class T> inline void cuno_test_number_of(cuno_test_value *r, const T &v) {
    if constexpr (__is_enum(T)) {
        cuno_test_value_of(r, static_cast<__underlying_type(T)>(v));
    } else {
        cuno_test_value_of(r, v);
    }
}
#if CUNO_TEST_SHOWS
/* Holds what operator<< writes, cut at the buffer's end. */
struct cuno_test_streambuf : std::streambuf {
    char *at;
    char *end;
    bool cut;
    cuno_test_streambuf(char *buffer, size_t size)
        : at(buffer), end(buffer + size - 4), cut(false) {
        *buffer = '\0';
    }
    int_type overflow(int_type c) override {
        if (c == traits_type::eof()) {
            return c;
        }
        if (at < end) {
            *at++ = static_cast<char>(c);
            *at = '\0';
        } else if (!cut) {
            cut = true;
            at[0] = '.';
            at[1] = '.';
            at[2] = '.';
            at[3] = '\0';
        }
        return c;
    }
};
template <class T, class = void> struct cuno_test_has_shift {
    static const bool value = false;
};
template <class T>
struct cuno_test_has_shift<T, typename cuno_test_void<decltype(cuno_test_declval<std::ostream &>()
                                                               << cuno_test_declval<const T &>())>::type> {
    static const bool value = true;
};
#endif
/* Writes `v` into `buffer` as a failure shows it. `Shows` is the value of
 * CUNO_TEST_SHOWS where the comparison was written, so a file with
 * <ostream> and one without instantiate different functions, rather than
 * two different definitions of one function. */
template <int Shows, class T> inline void cuno_test_show(const T &v, char *buffer, size_t size) {
    if constexpr (cuno_test_is_text<T>::value) {
        cuno_test_value value;
        cuno_test_text_of(&value, v);
        cuno_test_format(&value, buffer, size);
    } else if constexpr (cuno_test_is_number<T>::value) {
        cuno_test_value value;
        cuno_test_number_of(&value, v);
        cuno_test_format(&value, buffer, size);
    }
#if CUNO_TEST_SHOWS
    else if constexpr (Shows != 0 && cuno_test_has_shift<T>::value) {
        cuno_test_streambuf out(buffer, size);
        std::ostream stream(&out);
        stream << v;
    }
#endif
    else {
        (void)v;
        (void)size;
        buffer[0] = '{';
        buffer[1] = '?';
        buffer[2] = '}';
        buffer[3] = '\0';
    }
}
/* The types' own operator for each comparison, and whether there is one. */
template <int Op> struct cuno_test_operator;
#define CUNO_TEST_OPERATOR(op_, name, symbol)                                                  \
    template <class A, class B, class = void> struct cuno_test_has_##name {                    \
        static const bool value = false;                                                       \
    };                                                                                         \
    template <class A, class B>                                                                \
    struct cuno_test_has_##name<                                                               \
        A, B,                                                                                  \
        typename cuno_test_void<decltype(cuno_test_declval<const A &>()                        \
                                             symbol cuno_test_declval<const B &>())>::type> {  \
        static const bool value = true;                                                        \
    };                                                                                         \
    template <> struct cuno_test_operator<op_> {                                               \
        template <class A, class B> static bool holds(const A &a, const B &b) {                \
            static_assert(cuno_test_has_##name<A, B>::value,                                   \
                          "cuno_check_" #name " / cuno_require_" #name                         \
                          ": the two values have no " #symbol " to compare them with"         \
                          " (declare it in the type's namespace, where the header finds it)"); \
            if constexpr (cuno_test_has_##name<A, B>::value) {                                 \
                return !!(a symbol b);                                                         \
            } else {                                                                           \
                return false;                                                                  \
            }                                                                                  \
        }                                                                                      \
    };
CUNO_TEST_OPERATOR(CUNO_TEST_EQ, eq, ==)
CUNO_TEST_OPERATOR(CUNO_TEST_NE, ne, !=)
CUNO_TEST_OPERATOR(CUNO_TEST_LT, lt, <)
CUNO_TEST_OPERATOR(CUNO_TEST_LE, le, <=)
CUNO_TEST_OPERATOR(CUNO_TEST_GT, gt, >)
CUNO_TEST_OPERATOR(CUNO_TEST_GE, ge, >=)
#undef CUNO_TEST_OPERATOR
/* Comparison `Op` of `a` and `b`. Taken by reference, so a type that
 * converts to a number but cannot be copied (std::atomic<int>) compares as
 * it is; a bit-field binds to a temporary holding its value. */
/* The comparison and CUNO_TEST_SHOWS, passed as a value so the other
 * arguments are deduced: GCC warns of NULL bound to a reference only where
 * template arguments are given (-Wconversion-null). */
template <int Op, int Shows> struct cuno_test_how {};
template <int Op, int Shows, class A, class B>
inline void cuno_test_compare_of(cuno_test_how<Op, Shows>, const A &a, const B &b,
                                 const char *expression, const char *file, int line,
                                 int fatal) {
    cuno_test_value x;
    cuno_test_value y;
    if constexpr (cuno_test_is_text<A>::value && cuno_test_is_text<B>::value) {
        static_assert(cuno_test_char<typename cuno_test_unit<A>::type>::id ==
                          cuno_test_char<typename cuno_test_unit<B>::type>::id,
                      "cuno_check_* / cuno_require_*: compares strings of different character "
                      "types, which C++ does not compare either");
        cuno_test_text_of(&x, a);
        cuno_test_text_of(&y, b);
        cuno_test_compare(Op, &x, &y, expression, file, line, fatal);
    } else if constexpr (cuno_test_is_number<A>::value && cuno_test_is_number<B>::value) {
        cuno_test_number_of(&x, a);
        cuno_test_number_of(&y, b);
        cuno_test_compare(Op, &x, &y, expression, file, line, fatal);
    } else {
        cuno_test_inside(file, line);
        if (!cuno_test_operator<Op>::holds(a, b)) {
            char left[CUNO_TEST_SHOWN];
            char right[CUNO_TEST_SHOWN];
            cuno_test_show<Shows>(a, left, sizeof left);
            cuno_test_show<Shows>(b, right, sizeof right);
            cuno_test_shown_failed(Op, expression, file, line, left, right, fatal);
        }
    }
}
/* Converts an approximation's argument to long double by casting a
 * parameter: GCC's -Wuseless-cast flags a cast of a long double prvalue
 * (1.0L, a call), but not a cast through a reference. */
template <class T> inline long double cuno_test_widen(const T &v) {
    return static_cast<long double>(v);
}
#else
#define CUNO_TEST_FROM(name, type, field, kind_)                                               \
    static inline const cuno_test_value *cuno_test_##name(cuno_test_value *r, type v) {        \
        r->kind = kind_;                                                                       \
        r->as.field = v;                                                                       \
        return r;                                                                              \
    }
CUNO_TEST_FROM(signed, long long, i, CUNO_TEST_SIGNED)
CUNO_TEST_FROM(unsigned, unsigned long long, u, CUNO_TEST_UNSIGNED)
CUNO_TEST_FROM(float, long double, f, CUNO_TEST_FLOAT)
CUNO_TEST_FROM(pointer, const volatile void *, p, CUNO_TEST_POINTER)
#undef CUNO_TEST_FROM
static inline const cuno_test_value *cuno_test_text(cuno_test_value *r, const char *v) {
    r->kind = CUNO_TEST_TEXT;
    r->as.t.data = v;
    r->as.t.size = CUNO_TEST_TEXT_ENDS;
    r->as.t.width = 1;
    return r;
}
/* A float or a double widened to long double by a cast, not by passing it
 * to cuno_test_float, so -Wdouble-promotion does not warn. Clang would also
 * warn about a double where long double is wider, as on Linux, though not
 * on Windows, where the two are the same. */
#define CUNO_TEST_WIDEN(name, type)                                                            \
    static inline const cuno_test_value *cuno_test_##name(cuno_test_value *r, type v) {        \
        return cuno_test_float(r, (long double)v);                                             \
    }
CUNO_TEST_WIDEN(float_f, float)
CUNO_TEST_WIDEN(float_d, double)
#undef CUNO_TEST_WIDEN
/* Converts an approximation's argument to long double by casting a
 * parameter: casting a call (fi()) directly triggers GCC's
 * -Wbad-function-cast, and passing a float or double as a long double
 * triggers -Wdouble-promotion. The function is selected as CUNO_TEST_VALUE
 * selects, so an enum is passed as its integer type. Any other arithmetic
 * type (__int128, _Float16) is passed as a long double, as a direct cast
 * would convert it. */
#define CUNO_TEST_WIDE_FROM(name, type)                                                        \
    static inline long double cuno_test_wide_##name(type v) { return (long double)v; }
CUNO_TEST_WIDE_FROM(f, float)
CUNO_TEST_WIDE_FROM(d, double)
CUNO_TEST_WIDE_FROM(ld, long double)
CUNO_TEST_WIDE_FROM(s, long long)
CUNO_TEST_WIDE_FROM(u, unsigned long long)
#undef CUNO_TEST_WIDE_FROM
#define CUNO_TEST_WIDE(x)                                                                      \
    _Generic(1 ? (x) : (x), /* NOLINT(bugprone-branch-clone) */                                \
        _Bool: cuno_test_wide_u,                                                               \
        char: cuno_test_wide_s,                                                                \
        signed char: cuno_test_wide_s,                                                         \
        unsigned char: cuno_test_wide_u,                                                       \
        short: cuno_test_wide_s,                                                               \
        unsigned short: cuno_test_wide_u,                                                      \
        int: cuno_test_wide_s,                                                                 \
        unsigned int: cuno_test_wide_u,                                                        \
        long: cuno_test_wide_s,                                                                \
        unsigned long: cuno_test_wide_u,                                                       \
        long long: cuno_test_wide_s,                                                           \
        unsigned long long: cuno_test_wide_u,                                                  \
        float: cuno_test_wide_f,                                                               \
        double: cuno_test_wide_d,                                                              \
        long double: cuno_test_wide_ld,                                                        \
        default: cuno_test_wide_ld)(x)
/* A pointer to the value of x, held in a compound literal, which lives to
 * the end of the block the macro is used in.
 *
 * Chosen by the type of `1 ? (x) : (x)` rather than of x: the conditional
 * promotes an enum to its integer type, which MSVC's _Generic otherwise
 * matches with no integer type at all. It is not evaluated. Its two
 * branches are the same on purpose, so a NOLINT comment silences
 * clang-tidy's bugprone-branch-clone, which would otherwise flag every
 * caller. */
#define CUNO_TEST_VALUE(x)                                                                     \
    _Generic(1 ? (x) : (x), /* NOLINT(bugprone-branch-clone) */                                \
        _Bool: cuno_test_unsigned,                                                             \
        char: cuno_test_signed,                                                                \
        signed char: cuno_test_signed,                                                         \
        unsigned char: cuno_test_unsigned,                                                     \
        short: cuno_test_signed,                                                               \
        unsigned short: cuno_test_unsigned,                                                    \
        int: cuno_test_signed,                                                                 \
        unsigned int: cuno_test_unsigned,                                                      \
        long: cuno_test_signed,                                                                \
        unsigned long: cuno_test_unsigned,                                                     \
        long long: cuno_test_signed,                                                           \
        unsigned long long: cuno_test_unsigned,                                                \
        float: cuno_test_float_f,                                                              \
        double: cuno_test_float_d,                                                             \
        long double: cuno_test_float,                                                          \
        char *: cuno_test_text,                                                                \
        const char *: cuno_test_text,                                                          \
        default: cuno_test_pointer)(&(cuno_test_value){0, {0}}, x)
#endif

/* Registration: a function the C runtime calls before main. In C++ a static
 * object's initialiser does it. In C, Clang (clang-cl included) and GCC take
 * the constructor attribute; the MSVC compiler has none, so it is given the
 * function's pointer in the CRT's initialiser section, .CRT$XCU. That
 * pointer has an external name the linker is told to keep (/include):
 * nothing refers to it, so with /GL and /LTCG the linker would otherwise
 * drop it, and the test with it (testing.md, "Common rules").
 *
 * A test's name is a string, which cannot be an identifier, so every name a
 * test defines is made from __COUNTER__ (`id`), unique in the translation
 * unit, so tests made by one macro on one line, or in a file included at
 * the same line, each get their own. `id` is expanded once, in cuno_test,
 * and passed down, so a test's body, run function and registration share
 * it; CUNO_TEST_CAT pastes through a second macro so that it is expanded
 * first. Clang warns about __COUNTER__ under -Wpedantic, so cuno_test
 * turns that warning off around itself (and the warning about a warning
 * group an older Clang does not know); a cuno_test inside a user's own
 * macro is expanded before that, and still warns (testing.md, "Common
 * rules").
 *
 * The MSVC C pointer's external name must also differ between files, so it
 * carries CUNO_TEST_UNIT, which cuno defines for each C file of a test
 * build it compiles with MSVC (only MSVC's C takes this branch: clang-cl,
 * Clang and GCC use the constructor attribute). Without it the header stops
 * with an error rather than fall back to a name two files could share,
 * which would not link, or to selectany, which would drop a test silently. */
#define CUNO_TEST_CAT2(a, b) a##b
#define CUNO_TEST_CAT(a, b) CUNO_TEST_CAT2(a, b)
#define CUNO_TEST_STR2(x) #x
#define CUNO_TEST_STR(x) CUNO_TEST_STR2(x)
#if defined(__clang__)
#define CUNO_TEST_COUNTER_QUIET                                                                \
    _Pragma("clang diagnostic push")                                                           \
    _Pragma("clang diagnostic ignored \"-Wunknown-warning-option\"")                           \
    _Pragma("clang diagnostic ignored \"-Wc2y-extensions\"")
#define CUNO_TEST_COUNTER_LOUD _Pragma("clang diagnostic pop")
#else
#define CUNO_TEST_COUNTER_QUIET
#define CUNO_TEST_COUNTER_LOUD
#endif
/* `call` registers test `id` with the runtime (cuno_test_register); it is
 * called at the program's start. In C++ that is a global initialised by a
 * call, which clang's -Wglobal-constructors reports at the user's test, so
 * the warning is turned off around it: [lint] rules no-global-constructors
 * would otherwise fail every file with a test in it (dev-tools.md, "rules"). */
#if defined(__cplusplus) && defined(__clang__)
#define CUNO_TEST_REGISTER(id, call)                                                           \
    _Pragma("clang diagnostic push")                                                           \
    _Pragma("clang diagnostic ignored \"-Wglobal-constructors\"")                              \
    static const int CUNO_TEST_CAT(cuno_test_registered_, id) = (call, 0);                     \
    _Pragma("clang diagnostic pop")
#elif defined(__cplusplus)
#define CUNO_TEST_REGISTER(id, call)                                                           \
    static const int CUNO_TEST_CAT(cuno_test_registered_, id) = (call, 0);
#elif defined(_MSC_VER) && !defined(__clang__)
#if defined(CUNO_TEST) && !defined(CUNO_TEST_UNIT)
#error "cuno_test: CUNO_TEST_UNIT is not defined; build the tests with cuno test"
#endif
#pragma section(".CRT$XCU", read)
#if defined(_M_IX86)
#define CUNO_TEST_SYMBOL_PREFIX "_"
#else
#define CUNO_TEST_SYMBOL_PREFIX ""
#endif
#define CUNO_TEST_GLOBAL(id)                                                                   \
    CUNO_TEST_CAT(CUNO_TEST_CAT(cuno_test_initialiser_, CUNO_TEST_UNIT), CUNO_TEST_CAT(_, id))
#define CUNO_TEST_REGISTER(id, call)                                                           \
    static void CUNO_TEST_CAT(cuno_test_init_, id)(void) { call; }                             \
    __pragma(comment(linker, "/include:" CUNO_TEST_SYMBOL_PREFIX CUNO_TEST_STR(               \
                                 CUNO_TEST_GLOBAL(id))))                                       \
    __declspec(allocate(".CRT$XCU")) void (*CUNO_TEST_GLOBAL(id))(void) =                     \
        CUNO_TEST_CAT(cuno_test_init_, id);
#else
#define CUNO_TEST_REGISTER(id, call)                                                           \
    __attribute__((constructor)) static void CUNO_TEST_CAT(cuno_test_init_, id)(void) { call; }
#endif

#ifdef CUNO_TEST
/* nullptr where it exists: a 0 there triggers
 * -Wzero-as-null-pointer-constant. */
#if defined(__cplusplus)
#define CUNO_TEST_NULL nullptr
#else
#define CUNO_TEST_NULL NULL
#endif
#define cuno_test(name)                                                                        \
    CUNO_TEST_COUNTER_QUIET CUNO_TEST_AT(name, __COUNTER__) CUNO_TEST_COUNTER_LOUD
#define CUNO_TEST_AT(name, id)                                                                 \
    static void CUNO_TEST_CAT(cuno_test_body_, id)(void);                                      \
    static void CUNO_TEST_CAT(cuno_test_run_, id)(void *context) {                             \
        (void)context;                                                                         \
        CUNO_TEST_CAT(cuno_test_body_, id)();                                                  \
    }                                                                                          \
    static cuno_test_entry CUNO_TEST_CAT(cuno_test_entry_, id) = {                             \
        name, __FILE__, __LINE__, CUNO_TEST_CAT(cuno_test_run_, id), CUNO_TEST_NULL, 0};                       \
    CUNO_TEST_REGISTER(id, cuno_test_register(&CUNO_TEST_CAT(cuno_test_entry_, id)))           \
    static void CUNO_TEST_CAT(cuno_test_body_, id)(void)
#else
/* Marked unused for Clang, which warns about an unused static function in
 * the file being compiled, inline or not. */
#if defined(__GNUC__) || defined(__clang__)
#define CUNO_TEST_UNUSED __attribute__((unused))
#else
#define CUNO_TEST_UNUSED
#endif
#define cuno_test(name)                                                                        \
    CUNO_TEST_COUNTER_QUIET CUNO_TEST_UNUSED static inline void CUNO_TEST_CAT(                 \
        cuno_test_body_, __COUNTER__)(void) CUNO_TEST_COUNTER_LOUD
#endif

#define CUNO_TEST_TRUTH(e, expected, fatal)                                                    \
    cuno_test_truth((e) ? 1 : 0, expected, #e, __FILE__, __LINE__, fatal)
#ifdef __cplusplus
#define CUNO_TEST_COMPARE(op, a, b, fatal)                                                     \
    cuno_test_compare_of(cuno_test_how<op, CUNO_TEST_SHOWS>(), a, b, #a ", " #b, __FILE__,     \
                         __LINE__, fatal)
#else
#define CUNO_TEST_COMPARE(op, a, b, fatal)                                                     \
    cuno_test_compare(op, CUNO_TEST_VALUE(a), CUNO_TEST_VALUE(b), #a ", " #b, __FILE__,       \
                      __LINE__, fatal)
#endif
#ifdef __cplusplus
#define CUNO_TEST_APPROX(a, b, epsilon, fatal)                                                 \
    cuno_test_approx(cuno_test_widen(a), cuno_test_widen(b), cuno_test_widen(epsilon),         \
                     #a ", " #b ", " #epsilon, __FILE__, __LINE__, fatal)
#else
#define CUNO_TEST_APPROX(a, b, epsilon, fatal)                                                 \
    cuno_test_approx(CUNO_TEST_WIDE(a), CUNO_TEST_WIDE(b), CUNO_TEST_WIDE(epsilon),            \
                     #a ", " #b ", " #epsilon, __FILE__, __LINE__, fatal)
#endif

#define cuno_check(e) CUNO_TEST_TRUTH(e, 1, 0)
#define cuno_require(e) CUNO_TEST_TRUTH(e, 1, 1)
#define cuno_check_false(e) CUNO_TEST_TRUTH(e, 0, 0)
#define cuno_require_false(e) CUNO_TEST_TRUTH(e, 0, 1)
#define cuno_check_eq(a, b) CUNO_TEST_COMPARE(CUNO_TEST_EQ, a, b, 0)
#define cuno_check_ne(a, b) CUNO_TEST_COMPARE(CUNO_TEST_NE, a, b, 0)
#define cuno_check_lt(a, b) CUNO_TEST_COMPARE(CUNO_TEST_LT, a, b, 0)
#define cuno_check_le(a, b) CUNO_TEST_COMPARE(CUNO_TEST_LE, a, b, 0)
#define cuno_check_gt(a, b) CUNO_TEST_COMPARE(CUNO_TEST_GT, a, b, 0)
#define cuno_check_ge(a, b) CUNO_TEST_COMPARE(CUNO_TEST_GE, a, b, 0)
#define cuno_require_eq(a, b) CUNO_TEST_COMPARE(CUNO_TEST_EQ, a, b, 1)
#define cuno_require_ne(a, b) CUNO_TEST_COMPARE(CUNO_TEST_NE, a, b, 1)
#define cuno_require_lt(a, b) CUNO_TEST_COMPARE(CUNO_TEST_LT, a, b, 1)
#define cuno_require_le(a, b) CUNO_TEST_COMPARE(CUNO_TEST_LE, a, b, 1)
#define cuno_require_gt(a, b) CUNO_TEST_COMPARE(CUNO_TEST_GT, a, b, 1)
#define cuno_require_ge(a, b) CUNO_TEST_COMPARE(CUNO_TEST_GE, a, b, 1)
#define cuno_check_approx(a, b, epsilon) CUNO_TEST_APPROX(a, b, epsilon, 0)
#define cuno_require_approx(a, b, epsilon) CUNO_TEST_APPROX(a, b, epsilon, 1)
#define cuno_info(...) cuno_test_infof(__VA_ARGS__)
#define cuno_skip(reason) cuno_test_skip(reason)
#define cuno_expect_crash(text) cuno_test_expect_crash(text)

#endif

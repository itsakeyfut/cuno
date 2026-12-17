/*
 * The runtime of cuno's tests: the registry cuno/test.h registers into,
 * and the `main` of every test executable.
 * cuno compiles this file into each test build; it is not included.
 * See docs/en/specs/testing.md.
 *
 * Command line (the contract with cuno):
 *
 *   --list          write a `test` record for every registration, and exit 0
 *   --exact <name>  run that test and exit 0 when it passed or was skipped,
 *                   1 when it failed
 *
 * Both write to the file named by the environment variable
 * CUNO_TEST_RESULT (to stderr when it is not set), never to stdout, which is
 * the user's. On Windows the name and the path are read as UTF-16, so they
 * need not fit the code page. One record per line, ending in LF, fields
 * separated by a tab, with backslash, tab, CR and LF in a field written as
 * \\, \t, \r and \n:
 *
 *   test <name> <file> <line> <api> <unit>
 *                                  a registration (--list); <api> is always
 *                                  `macro` and <unit> always 0, kept for
 *                                  the cuno that reads them until the next
 *                                  release drops both. One test compiled
 *                                  into several translation units has a
 *                                  record for each; cuno decides which are
 *                                  the same place, by the file system
 *                                  rather than by how <file> is spelled.
 *   fail <file> <line> <message>   a check failed (the test goes on unless
 *                                  it was a require)
 *   info <text>                    supplementary information
 *   crash <text>                   from here on the test expects its process
 *                                  to end abnormally with <text>, possibly
 *                                  empty, in its standard error
 *                                  (cuno_expect_crash); a later one replaces
 *                                  it
 *   skip <reason>                  the test was skipped; nothing follows
 *   done                           the test ended; nothing follows
 *   start <name>                   with several --exact, before each test's
 *                                  records: what follows is that test's
 *
 * A test passed when the file ends with `done` and holds no `fail`; it was
 * skipped when it ends with `skip` and holds no `fail`. A file that ends any
 * other way means the test did not finish (a crash, a call to exit), which
 * cuno reports as a failure. Each record is flushed as it is written, so
 * what came before a crash is kept.
 *
 * A failed require, and a skip, end the process with exit(): every test
 * runs in a process of its own, so this needs neither exceptions nor
 * longjmp and works in builds without exceptions (testing.md, "Common
 * rules").
 */

/* MSVC's CRT deprecates getenv and fopen in favour of its _s functions,
 * which other C libraries lack; /W4 /WX would reject the file. */
#if defined(_MSC_VER) && !defined(_CRT_SECURE_NO_WARNINGS)
#define _CRT_SECURE_NO_WARNINGS
#endif

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The printf that formats a long double, and a user's `cuno_info`, which
 * may contain one. MinGW's long double is the x87's 80 bits, which the
 * UCRT's printf family reads as a 64-bit double; MinGW's own printf reads
 * it whole. */
#if defined(__MINGW32__)
#define cuno_test_snprintf_ld __mingw_snprintf
#define cuno_test_vsnprintf __mingw_vsnprintf
#else
#define cuno_test_snprintf_ld snprintf
#define cuno_test_vsnprintf vsnprintf
#endif

#ifdef _WIN32
/* The project may already define it; the guard avoids a redefinition. */
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

#include "test.h"

/* Zero-initialised, so registering works from any static initialiser,
 * whatever order translation units are initialised in. */
static cuno_test_entry *cuno_test_head;
static cuno_test_entry *cuno_test_tail;
#ifndef CUNO_TEST_NO_MAIN
static FILE *cuno_test_out;
static int cuno_test_failed;
/* Whether a test is running: its result file is open once --exact has
 * found it. */
#define CUNO_TEST_RUNNING (cuno_test_out != NULL)
#else
/* No cuno test runs in an executable without cuno's main (another
 * framework's), and nothing here writes a result (testing.md,
 * "Requirements for B"). The flag is never set, but it is read at run time.
 * A constant would let an optimiser (cl's across files under /GL and /LTCG
 * among them) treat the code after every check in the package's own tests
 * as unreachable and warn about it (C4702) in the user's files. */
static volatile int cuno_test_none;
#define CUNO_TEST_RUNNING (cuno_test_none != 0)
#endif

/* Ends the process when `macro` runs with no cuno test running: from
 * another framework's test, a static initialiser or a program of the
 * user's, where there is nowhere to write a result. The misuse is reported
 * on standard error, so it is visible on every C runtime rather than lost
 * or a silent stop (testing.md, "Common rules", "Calls outside a test").
 * `file` is NULL where the macro has no place. */
static void cuno_test_running(const char *macro, const char *file, int line) {
    if (CUNO_TEST_RUNNING) {
        return;
    }
    if (file != NULL) {
        fprintf(stderr, "error: %s at %s:%d ran outside a cuno test", macro, file, line);
    } else {
        fprintf(stderr, "error: %s ran outside a cuno test", macro);
    }
    fputs("; cuno's checks work only in a test that cuno_test defines\n", stderr);
    fflush(stderr);
    exit(2);
}

void cuno_test_inside(const char *file, int line) {
    cuno_test_running("a cuno check", file, line);
}
/* Whether `a` goes after `b`: a later file, a later line, or the same
 * place, which keeps the order they were registered in. */
static int cuno_test_after(const cuno_test_entry *a, const cuno_test_entry *b) {
    int order = strcmp(a->file, b->file);
    return order > 0 || (order == 0 && a->line >= b->line);
}

/* `entry` is the registration's own static storage, allocated by
 * cuno_test, so linking it allocates nothing before `main` (testing.md, "Common
 * rules", "Bundled runtime"). */
void cuno_test_register(cuno_test_entry *entry) {
    /* Kept in order of file, then line, after any registered at the same
     * place. Compilers run a file's initialisers in different orders (GCC
     * runs its constructors in reverse), and this keeps the list the same
     * on all of them. An entry that sorts at or after the last one is
     * appended directly, as cl and Clang register a file's tests in order. */
    if (cuno_test_tail == NULL || cuno_test_after(entry, cuno_test_tail)) {
        if (cuno_test_tail == NULL) {
            cuno_test_head = entry;
        } else {
            cuno_test_tail->next = entry;
        }
        cuno_test_tail = entry;
        return;
    }
    {
        cuno_test_entry **at = &cuno_test_head;
        while (*at != NULL && cuno_test_after(entry, *at)) {
            at = &(*at)->next;
        }
        entry->next = *at;
        *at = entry;
    }
}

#ifndef CUNO_TEST_NO_MAIN
static void cuno_test_field(const char *text) {
    fputc('\t', cuno_test_out);
    for (; *text != '\0'; text++) {
        switch (*text) {
        case '\\': fputs("\\\\", cuno_test_out); break;
        case '\t': fputs("\\t", cuno_test_out); break;
        case '\r': fputs("\\r", cuno_test_out); break;
        case '\n': fputs("\\n", cuno_test_out); break;
        default: fputc(*text, cuno_test_out); break;
        }
    }
}

static void cuno_test_number(int value) {
    char number[16];
    snprintf(number, sizeof number, "%d", value);
    cuno_test_field(number);
}

static void cuno_test_end_record(void) {
    fputc('\n', cuno_test_out);
    fflush(cuno_test_out);
}
#endif

void cuno_test_fail(const char *file, int line, const char *message, int fatal) {
    cuno_test_running("a cuno check", file, line);
#ifdef CUNO_TEST_NO_MAIN
    (void)message;
    (void)fatal;
#else
    cuno_test_failed = 1;
    fputs("fail", cuno_test_out);
    cuno_test_field(file);
    cuno_test_number(line);
    cuno_test_field(message);
    cuno_test_end_record();
    if (fatal) {
        fputs("done", cuno_test_out);
        cuno_test_end_record();
        exit(1);
    }
#endif
}

void cuno_test_info(const char *text) {
    cuno_test_running("cuno_info", NULL, 0);
#ifdef CUNO_TEST_NO_MAIN
    (void)text;
#else
    fputs("info", cuno_test_out);
    cuno_test_field(text);
    cuno_test_end_record();
#endif
}

/* From here on the test expects to stop with `text` in its standard error:
 * flushed at once, so the record survives the stop (testing.md, "Tests
 * that expect a crash"). */
void cuno_test_expect_crash(const char *text) {
    cuno_test_running("cuno_expect_crash", NULL, 0);
#ifdef CUNO_TEST_NO_MAIN
    (void)text;
#else
    fputs("crash", cuno_test_out);
    cuno_test_field(text);
    cuno_test_end_record();
#endif
}

/* A skip after a failed check still fails the test (testing.md, "Contract
 * between cuno and test executables"). */
void cuno_test_skip(const char *reason) {
    cuno_test_running("cuno_skip", NULL, 0);
#ifdef CUNO_TEST_NO_MAIN
    (void)reason;
#else
    fputs("skip", cuno_test_out);
    cuno_test_field(reason);
    cuno_test_end_record();
    exit(cuno_test_failed ? 1 : 0);
#endif
}

void cuno_test_infof(const char *format, ...) {
    char text[1024];
    va_list args;
    va_start(args, format);
    cuno_test_vsnprintf(text, sizeof text, format, args);
    va_end(args);
    cuno_test_info(text);
}

/* Unit `i` of a text, as a number: a byte, or a C++ wide character of 2
 * or 4 bytes, unsigned unless its width is negative (a signed wchar_t). */
static long long cuno_test_unit_at(const cuno_test_value *value, size_t i) {
    int width = value->as.t.width < 0 ? -value->as.t.width : value->as.t.width;
    const char *at = value->as.t.data + i * (size_t)width;
    switch (value->as.t.width) {
    case 2: {
        unsigned short unit;
        memcpy(&unit, at, sizeof unit);
        return unit;
    }
    case -2: {
        short unit;
        memcpy(&unit, at, sizeof unit);
        return unit;
    }
    case 4: {
        unsigned int unit;
        memcpy(&unit, at, sizeof unit);
        return unit;
    }
    case -4: {
        int unit;
        memcpy(&unit, at, sizeof unit);
        return unit;
    }
    default: return (unsigned char)*at;
    }
}

/* A text's size in units, counted to its first zero unit when not given. */
static size_t cuno_test_text_size(const cuno_test_value *value) {
    size_t n = 0;
    if (value->as.t.size != CUNO_TEST_TEXT_ENDS) {
        return value->as.t.size;
    }
    if (value->as.t.width == 1) {
        return strlen(value->as.t.data);
    }
    while (cuno_test_unit_at(value, n) != 0) {
        n++;
    }
    return n;
}

/* Text as a failure shows it: quoted, with `"`, `\` and control bytes
 * escaped, cut after its first 256 bytes with its whole size added
 * (testing.md, "Comparing and displaying values"). `size` is at least
 * CUNO_TEST_SHOWN. */
static void cuno_test_format_text(const cuno_test_value *value, char *buffer, size_t size) {
    const unsigned char *data = (const unsigned char *)value->as.t.data;
    size_t length;
    size_t i;
    size_t at = 0;
    if (data == NULL) {
        snprintf(buffer, size, "NULL");
        return;
    }
    length = cuno_test_text_size(value);
    buffer[at++] = '"';
    if (value->as.t.width != 1) {
        /* A C++ wide string: printable ASCII as it is, the same escapes,
         * every other unit by its number. */
        for (i = 0; i < length && i < 256; i++) {
            /* Shown by its bits: a negative signed wchar_t as its two's
             * complement. */
            unsigned long c = (unsigned long)cuno_test_unit_at(value, i) &
                              (value->as.t.width == 2 || value->as.t.width == -2 ? 0xFFFFUL
                                                                                 : 0xFFFFFFFFUL);
            switch (c) {
            case '"': at += (size_t)snprintf(buffer + at, size - at, "\\\""); break;
            case '\\': at += (size_t)snprintf(buffer + at, size - at, "\\\\"); break;
            case '\n': at += (size_t)snprintf(buffer + at, size - at, "\\n"); break;
            case '\r': at += (size_t)snprintf(buffer + at, size - at, "\\r"); break;
            case '\t': at += (size_t)snprintf(buffer + at, size - at, "\\t"); break;
            default:
                if (c >= 0x20 && c < 0x7F) {
                    buffer[at++] = (char)c;
                } else if (c <= 0xFFFF) {
                    at += (size_t)snprintf(buffer + at, size - at, "\\u%04lX", c);
                } else {
                    at += (size_t)snprintf(buffer + at, size - at, "\\U%08lX", c);
                }
                break;
            }
        }
        buffer[at++] = '"';
        buffer[at] = '\0';
        if (length > 256) {
            snprintf(buffer + at, size - at, " ... (%llu units)", (unsigned long long)length);
        }
        return;
    }
    for (i = 0; i < length && i < 256; i++) {
        unsigned char c = data[i];
        switch (c) {
        case '"': at += (size_t)snprintf(buffer + at, size - at, "\\\""); break;
        case '\\': at += (size_t)snprintf(buffer + at, size - at, "\\\\"); break;
        case '\n': at += (size_t)snprintf(buffer + at, size - at, "\\n"); break;
        case '\r': at += (size_t)snprintf(buffer + at, size - at, "\\r"); break;
        case '\t': at += (size_t)snprintf(buffer + at, size - at, "\\t"); break;
        default:
            if (c < 0x20 || c == 0x7F) {
                at += (size_t)snprintf(buffer + at, size - at, "\\x%02X", (unsigned)c);
            } else {
                buffer[at++] = (char)c;
            }
            break;
        }
    }
    buffer[at++] = '"';
    buffer[at] = '\0';
    if (length > 256) {
        snprintf(buffer + at, size - at, " ... (%llu bytes)", (unsigned long long)length);
    }
}

void cuno_test_format(const cuno_test_value *value, char *buffer, size_t size) {
    switch (value->kind) {
    case CUNO_TEST_TEXT: cuno_test_format_text(value, buffer, size); break;
    case CUNO_TEST_SIGNED: snprintf(buffer, size, "%lld", value->as.i); break;
    case CUNO_TEST_UNSIGNED: snprintf(buffer, size, "%llu", value->as.u); break;
    case CUNO_TEST_FLOAT: cuno_test_snprintf_ld(buffer, size, "%.17Lg", value->as.f); break;

    case CUNO_TEST_POINTER:
        if (value->as.p == NULL) {
            snprintf(buffer, size, "NULL");
        } else {
            snprintf(buffer, size, "%p", value->as.p);
        }
        break;
    default: snprintf(buffer, size, "?"); break;
    }
}

/* How a compares with b. */
enum { CUNO_TEST_BELOW, CUNO_TEST_SAME, CUNO_TEST_ABOVE, CUNO_TEST_UNORDERED };

/* Compares the values themselves: a negative signed value is below every
 * unsigned one, which C's own conversions would get wrong, and a NaN is
 * unordered with everything, so that only `ne` holds for it. */
static int cuno_test_order(const cuno_test_value *a, const cuno_test_value *b) {
    if (a->kind == CUNO_TEST_TEXT && b->kind == CUNO_TEST_TEXT) {
        /* By the bytes, then the length; a null text equals only another
         * null text, and is not read. */
        size_t m;
        size_t n;
        size_t i;
        if (a->as.t.data == NULL || b->as.t.data == NULL) {
            return a->as.t.data == b->as.t.data ? CUNO_TEST_SAME : CUNO_TEST_UNORDERED;
        }
        m = cuno_test_text_size(a);
        n = cuno_test_text_size(b);
        /* Unit by unit, each an unsigned number: bytes in their order, and
         * wide characters by value whatever the machine's byte order. */
        for (i = 0; i < m && i < n; i++) {
            long long x = cuno_test_unit_at(a, i);
            long long y = cuno_test_unit_at(b, i);
            if (x != y) {
                return x < y ? CUNO_TEST_BELOW : CUNO_TEST_ABOVE;
            }
        }
        return m < n ? CUNO_TEST_BELOW : m > n ? CUNO_TEST_ABOVE : CUNO_TEST_SAME;
    }
    if (a->kind == CUNO_TEST_FLOAT || b->kind == CUNO_TEST_FLOAT) {
        long double x = a->kind == CUNO_TEST_FLOAT    ? a->as.f
                        : a->kind == CUNO_TEST_SIGNED ? (long double)a->as.i
                                                      : (long double)a->as.u;
        long double y = b->kind == CUNO_TEST_FLOAT    ? b->as.f
                        : b->kind == CUNO_TEST_SIGNED ? (long double)b->as.i
                                                      : (long double)b->as.u;
        return x < y    ? CUNO_TEST_BELOW
               : x > y  ? CUNO_TEST_ABOVE
               : x == y ? CUNO_TEST_SAME
                        : CUNO_TEST_UNORDERED;
    }
    if (a->kind == CUNO_TEST_POINTER || b->kind == CUNO_TEST_POINTER ||
        a->kind == CUNO_TEST_TEXT || b->kind == CUNO_TEST_TEXT) {
        /* A pointer against an integer is a pointer against NULL written as
         * 0, which C++ allows; text against a pointer is its address. */
        const char *x = a->kind == CUNO_TEST_POINTER ? (const char *)a->as.p
                        : a->kind == CUNO_TEST_TEXT  ? a->as.t.data
                                                     : (const char *)(size_t)a->as.u;
        const char *y = b->kind == CUNO_TEST_POINTER ? (const char *)b->as.p
                        : b->kind == CUNO_TEST_TEXT  ? b->as.t.data
                                                     : (const char *)(size_t)b->as.u;
        return x < y ? CUNO_TEST_BELOW : x > y ? CUNO_TEST_ABOVE : CUNO_TEST_SAME;
    }
    if (a->kind == CUNO_TEST_SIGNED && b->kind == CUNO_TEST_SIGNED) {
        return a->as.i < b->as.i   ? CUNO_TEST_BELOW
               : a->as.i > b->as.i ? CUNO_TEST_ABOVE
                                   : CUNO_TEST_SAME;
    }
    if (a->kind == CUNO_TEST_SIGNED && a->as.i < 0) {
        return CUNO_TEST_BELOW;
    }
    if (b->kind == CUNO_TEST_SIGNED && b->as.i < 0) {
        return CUNO_TEST_ABOVE;
    }
    {
        unsigned long long x =
            a->kind == CUNO_TEST_SIGNED ? (unsigned long long)a->as.i : a->as.u;
        unsigned long long y =
            b->kind == CUNO_TEST_SIGNED ? (unsigned long long)b->as.i : b->as.u;
        return x < y ? CUNO_TEST_BELOW : x > y ? CUNO_TEST_ABOVE : CUNO_TEST_SAME;
    }
}

static const char *const cuno_test_op_names[] = {"eq", "ne", "lt", "le", "gt", "ge"};

static int cuno_test_holds(int op, int order) {
    switch (op) {
    case CUNO_TEST_EQ: return order == CUNO_TEST_SAME;
    case CUNO_TEST_NE: return order != CUNO_TEST_SAME;
    case CUNO_TEST_LT: return order == CUNO_TEST_BELOW;
    case CUNO_TEST_LE: return order == CUNO_TEST_BELOW || order == CUNO_TEST_SAME;
    case CUNO_TEST_GT: return order == CUNO_TEST_ABOVE;
    default: return order == CUNO_TEST_ABOVE || order == CUNO_TEST_SAME;
    }
}

void cuno_test_values_failed(const char *file, int line, const char *what, const char *left,
                             const char *right, int fatal) {
    char message[2 * CUNO_TEST_SHOWN + 600];
    snprintf(message, sizeof message, "%s failed\n  left:  %s\n  right: %s", what, left,
             right);
    cuno_test_fail(file, line, message, fatal);
}

void cuno_test_compare(int op, const cuno_test_value *a, const cuno_test_value *b,
                       const char *expression, const char *file, int line, int fatal) {
    char left[CUNO_TEST_SHOWN];
    char right[CUNO_TEST_SHOWN];
    cuno_test_value x = *a;
    cuno_test_value y = *b;
    cuno_test_running("a cuno check", file, line);
    if (cuno_test_holds(op, cuno_test_order(a, b))) {
        return;
    }
    /* Text compared with a pointer was compared by its address, and is
     * shown as one. */
    if ((x.kind == CUNO_TEST_TEXT) != (y.kind == CUNO_TEST_TEXT)) {
        cuno_test_value *text = x.kind == CUNO_TEST_TEXT ? &x : &y;
        const char *data = text->as.t.data;
        text->kind = CUNO_TEST_POINTER;
        text->as.p = data;
    }
    cuno_test_format(&x, left, sizeof left);
    cuno_test_format(&y, right, sizeof right);
    cuno_test_shown_failed(op, expression, file, line, left, right, fatal);
}

void cuno_test_shown_failed(int op, const char *expression, const char *file, int line,
                            const char *left, const char *right, int fatal) {
    char what[512];
    snprintf(what, sizeof what, "%s(%s)", cuno_test_op_names[op], expression);
    cuno_test_values_failed(file, line, what, left, right, fatal);
}

void cuno_test_approx(long double a, long double b, long double epsilon,
                      const char *expression, const char *file, int line, int fatal) {
    char left[64];
    char right[64];
    char what[512];
    long double difference = a > b ? a - b : b - a;
    cuno_test_running("a cuno check", file, line);
    if (difference <= epsilon) {
        return;
    }
    cuno_test_snprintf_ld(left, sizeof left, "%.17Lg", a);
    cuno_test_snprintf_ld(right, sizeof right, "%.17Lg", b);
    snprintf(what, sizeof what, "approx(%s)", expression);
    cuno_test_values_failed(file, line, what, left, right, fatal);
}

void cuno_test_truth(int value, int expected, const char *expression, const char *file,
                     int line, int fatal) {
    char message[512];
    cuno_test_running("a cuno check", file, line);
    if ((value != 0) == (expected != 0)) {
        return;
    }
    snprintf(message, sizeof message, "%s(%s) failed",
             fatal ? (expected ? "require" : "require_false")
                   : (expected ? "check" : "check_false"),
             expression);
    cuno_test_fail(file, line, message, fatal);
}

/* What follows lists and runs the tests. A test executable of another
   framework (GoogleTest, Catch2) runs its own tests with its own main; it
   takes the registrations above alone, for the package's in-source tests,
   which run in their own executable (cuno/test_registry.c). */
#ifndef CUNO_TEST_NO_MAIN

/* A name has to be one line to be chosen with --exact. */
static int cuno_test_check_names(void) {
    const cuno_test_entry *entry;
    int ok = 1;
    for (entry = cuno_test_head; entry != NULL; entry = entry->next) {
        if (strpbrk(entry->name, "\r\n") != NULL || entry->name[0] == '\0') {
            fprintf(stderr, "error: the test at %s:%d has a name that is empty or spans lines\n",
                    entry->file, entry->line);
            ok = 0;
        }
    }
    return ok;
}

static int cuno_test_open(void) {
#ifdef _WIN32
    const wchar_t *path = _wgetenv(L"CUNO_TEST_RESULT");
    cuno_test_out = path != NULL && path[0] != L'\0' ? _wfopen(path, L"wb") : stderr;
#else
    const char *path = getenv("CUNO_TEST_RESULT");
    cuno_test_out = path != NULL && path[0] != '\0' ? fopen(path, "wb") : stderr;
#endif
    if (cuno_test_out == NULL) {
        fputs("error: cannot write the result file named by CUNO_TEST_RESULT\n", stderr);
        return 0;
    }
    return 1;
}

#if defined(CUNO_COVERAGE) && !defined(_WIN32)
#include <pthread.h>

/* A forked child inherits the parent's coverage counters and writes them
   when it exits, so the parent's counts before the fork would be counted
   twice. The child starts from zero and counts only what it runs. GCC
   does this itself only where `fork` is a builtin, which `-std=c17` turns
   off; clang never does (testing.md, "Coverage"). */
#if defined(__clang__)
void __llvm_profile_reset_counters(void);
static void cuno_test_forked(void) { __llvm_profile_reset_counters(); }
#else
void __gcov_reset(void);
static void cuno_test_forked(void) { __gcov_reset(); }
#endif
#endif

/* `release`, when there is one, frees the copies `main` made of the
 * arguments: called once the test is found, before it runs, so that what
 * the test sees allocated is its own (testing.md, "Common rules"). */
static int cuno_test_main(int argc, char **argv, void (*release)(int, char **)) {
    cuno_test_entry *entry;
#if defined(CUNO_COVERAGE) && !defined(_WIN32)
    pthread_atfork(NULL, NULL, cuno_test_forked);
#endif
    if (!cuno_test_check_names()) {
        return 1;
    }
    if (argc == 2 && strcmp(argv[1], "--list") == 0) {
        if (!cuno_test_open()) {
            return 2;
        }
        for (entry = cuno_test_head; entry != NULL; entry = entry->next) {
            fputs("test", cuno_test_out);
            cuno_test_field(entry->name);
            cuno_test_field(entry->file);
            cuno_test_number(entry->line);
            cuno_test_field("macro");
            cuno_test_number(0);
            cuno_test_end_record();
        }
        return 0;
    }
    {
        int i;
        int chosen = 0;
        if (argc < 3 || argc % 2 == 0) {
            fputs("usage: --list | --exact <name> [--exact <name>]...\n"
                  "This is a test executable built by `cuno test`, which runs it.\n",
                  stderr);
            return 2;
        }
        for (i = 1; i < argc; i += 2) {
            if (strcmp(argv[i], "--exact") != 0) {
                fputs("usage: --list | --exact <name> [--exact <name>]...\n", stderr);
                return 2;
            }
            /* The first registration: cuno has already refused a name
             * registered at two different places. */
            for (entry = cuno_test_head; entry != NULL; entry = entry->next) {
                if (strcmp(entry->name, argv[i + 1]) == 0) {
                    break;
                }
            }
            if (entry == NULL) {
                fprintf(stderr, "error: no test named `%s`\n", argv[i + 1]);
                return 2;
            }
            chosen += entry->chosen == 0;
            entry->chosen = 1;
        }
        if (!cuno_test_open()) {
            return 2;
        }
        if (release != NULL) {
            release(argc, argv);
        }
        /* Several tests run in turn in this one process, each test's
         * records after a `start` record naming it (testing.md, "Execution
         * model: running tests together"); a failed require or a skip ends
         * the process, and cuno runs those after it again on their own. */
        for (entry = cuno_test_head; entry != NULL; entry = entry->next) {
            if (!entry->chosen) {
                continue;
            }
            if (chosen > 1) {
                fputs("start", cuno_test_out);
                cuno_test_field(entry->name);
                cuno_test_end_record();
            }
            entry->run(NULL);
            fputs("done", cuno_test_out);
            cuno_test_end_record();
        }
        return cuno_test_failed ? 1 : 0;
    }
}

#ifdef _WIN32
/* The arguments as UTF-16, converted to UTF-8, the encoding test names are
 * compiled in: char arguments are in the code page, which may not hold
 * them. The entry point is `main` all the same, not `wmain`: a `main` of the
 * user's linked in by mistake (a file under tests/ with one) is then a
 * duplicate the linker refuses, rather than an entry point the linker
 * prefers, with the tests never running. */
#include <shellapi.h>
/* The debug C runtime (`/MDd`, `/MTd`) reports through a window of its own. */
#if defined(_MSC_VER) && defined(_DEBUG)
#include <crtdbg.h>
#endif
/* For the MSVC ABI's linkers; MinGW's GCC links shell32 by default, and
 * warns about the pragma (an error under warnings-as-errors). */
#if defined(_MSC_VER)
#pragma comment(lib, "shell32")
#endif
static void cuno_test_release(int argc, char **argv) {
    int i;
    for (i = 0; i < argc; i++) {
        free(argv[i]);
    }
    free(argv);
}
int main(void) {
    int argc = 0;
    wchar_t **wargv;
    /* No window ever waits for a click: the C runtime's messages (an
     * assert, abort) go to standard error, abort does not hand the process
     * to Windows Error Reporting, and a crash shows no dialog. A test that
     * stops then ends at once, with its message where cuno captures it
     * (testing.md, "Tests that expect a crash"). */
    _set_error_mode(_OUT_TO_STDERR);
    _set_abort_behavior(0, _CALL_REPORTFAULT);
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
#if defined(_MSC_VER) && defined(_DEBUG)
    _CrtSetReportMode(_CRT_WARN, _CRTDBG_MODE_FILE);
    _CrtSetReportFile(_CRT_WARN, _CRTDBG_FILE_STDERR);
    _CrtSetReportMode(_CRT_ERROR, _CRTDBG_MODE_FILE);
    _CrtSetReportFile(_CRT_ERROR, _CRTDBG_FILE_STDERR);
    _CrtSetReportMode(_CRT_ASSERT, _CRTDBG_MODE_FILE);
    _CrtSetReportFile(_CRT_ASSERT, _CRTDBG_FILE_STDERR);
#endif
    wargv = CommandLineToArgvW(GetCommandLineW(), &argc);
    char **argv;
    int i;
    if (wargv == NULL) {
        fputs("error: cannot read the arguments\n", stderr);
        return 2;
    }
    argv = (char **)calloc((size_t)argc + 1, sizeof *argv);
    if (argv == NULL) {
        fputs("error: out of memory reading the arguments\n", stderr);
        return 2;
    }
    for (i = 0; i < argc; i++) {
        int size = WideCharToMultiByte(CP_UTF8, 0, wargv[i], -1, NULL, 0, NULL, NULL);
        argv[i] = (char *)malloc(size > 0 ? (size_t)size : 1);
        if (argv[i] == NULL) {
            fputs("error: out of memory reading the arguments\n", stderr);
            return 2;
        }
        argv[i][0] = '\0';
        if (size > 0) {
            WideCharToMultiByte(CP_UTF8, 0, wargv[i], -1, argv[i], size, NULL, NULL);
        }
    }
    LocalFree(wargv);
    return cuno_test_main(argc, argv, cuno_test_release);
}
#else
int main(int argc, char **argv) { return cuno_test_main(argc, argv, NULL); }
#endif

#endif /* CUNO_TEST_NO_MAIN */

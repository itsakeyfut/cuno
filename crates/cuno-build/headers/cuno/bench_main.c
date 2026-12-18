/*
 * The runtime of cuno's benchmarks: the registry cuno/bench.h registers
 * into, the clock, the samples, and the `main` of every benchmark
 * executable. cuno compiles this file into each benchmark build; it is not
 * included. See docs/en/specs/testing.md, "Benchmarks".
 *
 * Command line (the contract with cuno):
 *
 *   --list          write a `bench` record for every registration, and exit 0
 *   --exact <name>  run that benchmark and exit 0 when it measured, 1 when it
 *                   could not
 *
 * Both write to the file named by the environment variable
 * CUNO_BENCH_RESULT (to stderr when it is not set), never to stdout, which
 * is the user's. One record per line, ending in LF, fields separated by a
 * tab, with backslash, tab, CR and LF in a field written as \\, \t, \r and
 * \n, as the test runtime writes them:
 *
 *   bench <name> <file> <line>     a registration (--list)
 *   sample <iterations> <ns>       one sample: the loop's body ran
 *                                  <iterations> times in <ns> nanoseconds
 *   error <message>                the benchmark measured nothing usable
 *   done                           the benchmark ended; nothing follows
 *
 * The number of times the body runs in a sample is doubled from 1 until a
 * sample takes at least 1 ms, then that many times SAMPLES samples are
 * written. cuno computes the median and the spread from them.
 */

/* MSVC's CRT deprecates getenv and fopen in favour of its _s functions. */
#if defined(_MSC_VER) && !defined(_CRT_SECURE_NO_WARNINGS)
#define _CRT_SECURE_NO_WARNINGS
#endif

/* clock_gettime, which a strict C standard (`-std=c11`) leaves out.
   POSIX.1-2001, not 1993: macOS's <stdio.h> declares snprintf only from
   200112L, where glibc declares it for any C99 compile. */
#if !defined(_WIN32) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200112L
#endif

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
/* The project may already define it; the guard avoids a redefinition. */
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <time.h>
#endif

#include "bench.h"

/* The samples written once the count is settled. */
#define CUNO_BENCH_SAMPLES 30
/* The shortest sample the count is doubled to, in nanoseconds. */
#define CUNO_BENCH_SHORTEST 1000000.0
/* The most times the body runs in a sample: a body the optimiser left
 * empty never takes 1 ms, and doubling stops here rather than overflow. */
#define CUNO_BENCH_MOST ((size_t)1 << 40)

volatile long long cuno_bench_sink_integer;
volatile double cuno_bench_sink_floating;
const volatile void *volatile cuno_bench_sink_pointer;

/* Zero-initialised, so registering works from any static initialiser. */
static cuno_bench_entry *cuno_bench_head;
static cuno_bench_entry *cuno_bench_tail;
static FILE *cuno_bench_out;

void cuno_bench_register(cuno_bench_entry *entry) {
    entry->next = NULL;
    if (cuno_bench_tail == NULL) {
        cuno_bench_head = entry;
    } else {
        cuno_bench_tail->next = entry;
    }
    cuno_bench_tail = entry;
}

static double cuno_bench_now(void) {
#ifdef _WIN32
    static LARGE_INTEGER frequency;
    LARGE_INTEGER counter;
    if (frequency.QuadPart == 0) {
        QueryPerformanceFrequency(&frequency);
    }
    QueryPerformanceCounter(&counter);
    return (double)counter.QuadPart * 1e9 / (double)frequency.QuadPart;
#else
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (double)now.tv_sec * 1e9 + (double)now.tv_nsec;
#endif
}

static void cuno_bench_field(const char *text) {
    fputc('\t', cuno_bench_out);
    for (; *text != '\0'; text++) {
        switch (*text) {
        case '\\': fputs("\\\\", cuno_bench_out); break;
        case '\t': fputs("\\t", cuno_bench_out); break;
        case '\r': fputs("\\r", cuno_bench_out); break;
        case '\n': fputs("\\n", cuno_bench_out); break;
        default: fputc(*text, cuno_bench_out); break;
        }
    }
}

static void cuno_bench_end_record(void) {
    fputc('\n', cuno_bench_out);
    fflush(cuno_bench_out);
}

/* The state of the running benchmark: not yet in its loop, settling the
 * count, writing samples, past its loop, or left its loop early. */
enum {
    CUNO_BENCH_BEFORE,
    CUNO_BENCH_SETTLING,
    CUNO_BENCH_SAMPLING,
    CUNO_BENCH_AFTER,
    CUNO_BENCH_BROKEN
};
static int cuno_bench_state;
static size_t cuno_bench_count;
static int cuno_bench_written;
static double cuno_bench_started;
/* Set when the benchmark entered a second loop. */
static int cuno_bench_loops;
/* Whether the loop's body ran all the iterations the sample requested. */
static int cuno_bench_whole;

void cuno_bench_ran(void) { cuno_bench_whole = 1; }

size_t cuno_bench_next(void) {
    double ended = cuno_bench_now();
    /* A sample left early (`break`) ran fewer iterations than it records. */
    if ((cuno_bench_state == CUNO_BENCH_SETTLING || cuno_bench_state == CUNO_BENCH_SAMPLING) &&
        !cuno_bench_whole) {
        cuno_bench_state = CUNO_BENCH_BROKEN;
        return 0;
    }
    cuno_bench_whole = 0;
    switch (cuno_bench_state) {
    case CUNO_BENCH_BEFORE:
        cuno_bench_state = CUNO_BENCH_SETTLING;
        cuno_bench_count = 1;
        break;
    case CUNO_BENCH_SETTLING:
        if (ended - cuno_bench_started < CUNO_BENCH_SHORTEST && cuno_bench_count < CUNO_BENCH_MOST) {
            cuno_bench_count *= 2;
        } else {
            cuno_bench_state = CUNO_BENCH_SAMPLING;
        }
        break;
    case CUNO_BENCH_SAMPLING: {
        char number[32];
        fputs("sample", cuno_bench_out);
        snprintf(number, sizeof number, "%llu", (unsigned long long)cuno_bench_count);
        cuno_bench_field(number);
        snprintf(number, sizeof number, "%.0f", ended - cuno_bench_started);
        cuno_bench_field(number);
        cuno_bench_end_record();
        if (++cuno_bench_written == CUNO_BENCH_SAMPLES) {
            cuno_bench_state = CUNO_BENCH_AFTER;
            return 0;
        }
        break;
    }
    case CUNO_BENCH_BROKEN:
        return 0;
    default:
        /* A second cuno_bench_loop: nothing more is measured. */
        cuno_bench_loops = 1;
        return 0;
    }
    cuno_bench_started = cuno_bench_now();
    return cuno_bench_count;
}

static int cuno_bench_open(void) {
#ifdef _WIN32
    const wchar_t *path = _wgetenv(L"CUNO_BENCH_RESULT");
    cuno_bench_out = path != NULL && path[0] != L'\0' ? _wfopen(path, L"wb") : stderr;
#else
    const char *path = getenv("CUNO_BENCH_RESULT");
    cuno_bench_out = path != NULL && path[0] != '\0' ? fopen(path, "wb") : stderr;
#endif
    if (cuno_bench_out == NULL) {
        fputs("error: cannot write the result file named by CUNO_BENCH_RESULT\n", stderr);
        return 0;
    }
    return 1;
}

static int cuno_bench_error(const char *message) {
    fputs("error", cuno_bench_out);
    cuno_bench_field(message);
    cuno_bench_end_record();
    return 1;
}

static int cuno_bench_main(int argc, char **argv) {
    cuno_bench_entry *entry;
    char number[16];
    if (argc == 2 && strcmp(argv[1], "--list") == 0) {
        if (!cuno_bench_open()) {
            return 2;
        }
        for (entry = cuno_bench_head; entry != NULL; entry = entry->next) {
            fputs("bench", cuno_bench_out);
            cuno_bench_field(entry->name);
            cuno_bench_field(entry->file);
            snprintf(number, sizeof number, "%d", entry->line);
            cuno_bench_field(number);
            cuno_bench_end_record();
        }
        return 0;
    }
    if (argc != 3 || strcmp(argv[1], "--exact") != 0) {
        fputs("usage: --list | --exact <name>\n"
              "This is a benchmark executable built by `cuno bench`, which runs it.\n",
              stderr);
        return 2;
    }
    for (entry = cuno_bench_head; entry != NULL; entry = entry->next) {
        if (strcmp(entry->name, argv[2]) == 0) {
            break;
        }
    }
    if (entry == NULL) {
        fprintf(stderr, "error: no benchmark named `%s`\n", argv[2]);
        return 2;
    }
    if (!cuno_bench_open()) {
        return 2;
    }
    entry->run();
    if (cuno_bench_state == CUNO_BENCH_BEFORE) {
        return cuno_bench_error("the benchmark has no cuno_bench_loop");
    }
    if (cuno_bench_loops) {
        return cuno_bench_error("the benchmark has more than one cuno_bench_loop");
    }
    if (cuno_bench_state != CUNO_BENCH_AFTER) {
        return cuno_bench_error("the benchmark left its cuno_bench_loop before it ended");
    }
    fputs("done", cuno_bench_out);
    cuno_bench_end_record();
    return 0;
}

#ifdef _WIN32
/* Reads the arguments as UTF-16 and converts them to UTF-8, the encoding
 * that names are compiled in, as the test runtime does. */
#include <shellapi.h>
#if defined(_MSC_VER)
#pragma comment(lib, "shell32")
#endif
int main(void) {
    int argc = 0;
    int i;
    int code;
    char **argv;
    wchar_t **wargv;
    /* No window ever waits for a click: a benchmark that stops ends at
     * once, with its message where cuno captures it. */
    _set_error_mode(_OUT_TO_STDERR);
    _set_abort_behavior(0, _CALL_REPORTFAULT);
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    wargv = CommandLineToArgvW(GetCommandLineW(), &argc);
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
    code = cuno_bench_main(argc, argv);
    for (i = 0; i < argc; i++) {
        free(argv[i]);
    }
    free(argv);
    return code;
}
#else
int main(int argc, char **argv) { return cuno_bench_main(argc, argv); }
#endif

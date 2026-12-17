//! The stand-in program custom rules run: `tool <mode> <in> <out> ...`
//! copies `<in>` to `<out>`, and logs each run as a file of its own under
//! `runs/` in the directory it runs in. The modes: `copy`, `slow` (waits
//! 1.5 s first), `half` and `skip` (writes nothing), `two` (two outputs),
//! `fail`, `dep` (`tool dep <in> <depfile> <read>`: writes only a
//! dependency file naming `<in>` and `<read>`, as dxc's `-MD -MF` run does),
//! `say` (prints `said <in>` on standard output and `warned <in>` on
//! standard error, then copies) and `name` (prints as `say` does, then
//! writes its own program's name, `argv[0]`, as `<out>`).

use std::sync::OnceLock;

use super::Project;

const SOURCE: &str = r#"#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#define make_dir(name) CreateDirectoryA(name, NULL)
#define wait_ms(ms) Sleep(ms)
#else
#include <sys/stat.h>
#include <time.h>
#define make_dir(name) mkdir(name, 0777)
static void wait_ms(long ms) {
    struct timespec t = { ms / 1000, (ms % 1000) * 1000000L };
    nanosleep(&t, NULL);
}
#endif
static int copy(const char *from, const char *to) {
    FILE *in = fopen(from, "rb");
    FILE *out = fopen(to, "wb");
    if (!in || !out) { fprintf(stderr, "cannot open\n"); return 3; }
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, in)) > 0) fwrite(buf, 1, n, out);
    fclose(in);
    fclose(out);
    return 0;
}
int main(int argc, char **argv) {
    if (argc < 4) return 2;
    /* A file of its own per run, made new: rules run at once, and appends
       from two processes to one file can lose a line on Windows. */
    make_dir("runs");
    for (int i = 0; i < 100000; i++) {
        char name[64];
        snprintf(name, sizeof name, "runs/%d.log", i);
        FILE *log = fopen(name, "wx");
        if (log) { fprintf(log, "%s\n", argv[2]); fclose(log); break; }
    }
    if (strcmp(argv[1], "fail") == 0) { fprintf(stderr, "boom\n"); return 1; }
    if (strcmp(argv[1], "skip") == 0) return 0;
    if (strcmp(argv[1], "say") == 0 || strcmp(argv[1], "name") == 0) {
        printf("said %s\n", argv[2]);
        fprintf(stderr, "warned %s\n", argv[2]);
    }
    if (strcmp(argv[1], "name") == 0) {
        FILE *out = fopen(argv[3], "w");
        if (!out) { fprintf(stderr, "cannot open\n"); return 3; }
        fprintf(out, "%s", argv[0]);
        fclose(out);
        return 0;
    }
    if (strcmp(argv[1], "dep") == 0) {
        if (argc < 5) return 2;
        FILE *d = fopen(argv[3], "w");
        if (!d) { fprintf(stderr, "cannot open\n"); return 3; }
        fprintf(d, "x: %s %s\n", argv[2], argv[4]);
        fclose(d);
        return 0;
    }
    if (strcmp(argv[1], "half") == 0) return copy(argv[2], argv[3]);
    if (strcmp(argv[1], "two") == 0) {
        int r = copy(argv[2], argv[3]);
        return r ? r : copy(argv[2], argv[4]);
    }
    if (strcmp(argv[1], "slow") == 0) wait_ms(1500);
    int r = copy(argv[2], argv[3]);
    if (r) return r;
    if (argc >= 6) {
        FILE *d = fopen(argv[4], "w");
        fprintf(d, "%s: %s %s\n", argv[3], argv[2], argv[5]);
        fclose(d);
    }
    return 0;
}
"#;

/// The tool's executable, built once per test binary with `compiler`.
pub fn built(compiler: &str) -> &'static [u8] {
    static EXE: OnceLock<Vec<u8>> = OnceLock::new();
    EXE.get_or_init(|| {
        let p = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
            )
            .file("src/main.c", SOURCE);
        let run = p.cuno(&["build", "--compiler", compiler]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let built = format!("target/debug/tool{}", std::env::consts::EXE_SUFFIX);
        std::fs::read(p.path().join(built)).unwrap()
    })
}

// Logs at several levels to standard output, with a pattern that leaves
// out the time, then raises the level and logs again.
#include <spdlog/sinks/stdout_sinks.h>
#include <spdlog/spdlog.h>

int main() {
    auto log = spdlog::stdout_logger_st("app");
    log->set_pattern("[%n] [%l] %v");
    log->set_level(spdlog::level::debug);
    log->debug("loading {} assets", 3);
    log->info("window {}x{}", 1280, 720);
    log->warn("vsync is {}", "off");

    log->set_level(spdlog::level::warn);
    log->info("not shown");
    log->error("lost device {}", 0);
    log->flush();
    return 0;
}

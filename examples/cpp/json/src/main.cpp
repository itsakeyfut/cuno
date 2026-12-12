// Reads a JSON text, raises a value and adds a key, and prints the result.
#include <cstdio>

#include <nlohmann/json.hpp>

int main() {
    nlohmann::json config =
        nlohmann::json::parse(R"({"name": "cuno", "level": 1, "tags": ["c", "c++"]})");
    config["level"] = config["level"].get<int>() + 1;
    config["tags"].push_back("build");
    config["done"] = true;
    std::printf("%s\n", config.dump(2).c_str());
    return 0;
}

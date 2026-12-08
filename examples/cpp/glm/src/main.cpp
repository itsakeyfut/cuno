// Turns a vector a quarter turn about the z axis, then moves a point with
// a translation matrix, and prints both.
#include <cmath>
#include <cstdio>

#include <glm/glm.hpp>
#include <glm/gtc/matrix_transform.hpp>

namespace {

// Prints `v`, each component rounded to a whole number.
void print(const glm::vec3& v) {
    std::printf("(%.0f, %.0f, %.0f)\n", std::round(v.x) + 0.0, std::round(v.y) + 0.0,
                std::round(v.z) + 0.0);
}

} // namespace

int main() {
    const glm::mat4 turn =
        glm::rotate(glm::mat4(1.0F), glm::radians(90.0F), glm::vec3(0.0F, 0.0F, 1.0F));
    print(glm::vec3(turn * glm::vec4(1.0F, 0.0F, 0.0F, 0.0F)));

    const glm::mat4 move = glm::translate(glm::mat4(1.0F), glm::vec3(1.0F, 2.0F, 3.0F));
    print(glm::vec3(move * glm::vec4(1.0F, 1.0F, 1.0F, 1.0F)));
    return 0;
}

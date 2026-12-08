#include <GLFW/glfw3.h>
#include <stdio.h>

int main(void) {
    int major = 0;
    int minor = 0;
    int revision = 0;
    // Needs no display, so this runs on a machine without one.
    glfwGetVersion(&major, &minor, &revision);
    printf("GLFW %d.%d.%d\n", major, minor, revision);
    return 0;
}

// Writes a small image as PNG with stb_image_write and reads it back with
// stb_image, all in memory, then checks that the pixels survived.
#define STB_IMAGE_WRITE_IMPLEMENTATION
#include <stb_image_write.h>
#define STB_IMAGE_IMPLEMENTATION
#include <stb_image.h>

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { WIDTH = 4, HEIGHT = 2, CHANNELS = 3, ROW = WIDTH * CHANNELS };

// The PNG as stb_image_write hands it over, piece by piece.
struct buffer {
    unsigned char *data;
    int size;
};

static void append(void *context, void *data, int size) {
    struct buffer *png = context;
    unsigned char *grown = realloc(png->data, (size_t)png->size + (size_t)size);
    if (grown == NULL) {
        // The PNG comes out short, and reading it back says so.
        return;
    }
    const unsigned char *bytes = data;
    for (int i = 0; i < size; ++i) {
        grown[png->size + i] = bytes[i];
    }
    png->data = grown;
    png->size += size;
}

int main(void) {
    unsigned char pixels[WIDTH * HEIGHT * CHANNELS];
    for (int i = 0; i < WIDTH * HEIGHT * CHANNELS; ++i) {
        pixels[i] = (unsigned char)(i * 10);
    }
    struct buffer png = {NULL, 0};
    if (!stbi_write_png_to_func(append, &png, WIDTH, HEIGHT, CHANNELS, pixels, ROW)) {
        puts("could not write the PNG");
        return 1;
    }
    int width = 0;
    int height = 0;
    int channels = 0;
    unsigned char *read =
        stbi_load_from_memory(png.data, png.size, &width, &height, &channels, CHANNELS);
    if (read == NULL) {
        printf("could not read the PNG: %s\n", stbi_failure_reason());
        free(png.data);
        return 1;
    }
    printf("PNG %dx%d, %d channels\n", width, height, channels);
    printf("pixels match: %s\n", memcmp(read, pixels, sizeof pixels) == 0 ? "yes" : "no");
    stbi_image_free(read);
    free(png.data);
    return 0;
}

// Loads a glTF scene with tinygltf, prints its meshes and nodes, and
// decodes the image its material uses with stb_image: tinygltf v3 reads
// the scene and leaves images to the program.
#define STB_IMAGE_IMPLEMENTATION
#include <stb_image.h>
#include <tiny_gltf_v3.h>

#include <stdio.h>
#include <string.h>

int main(void) {
    const char *path = "assets/triangle.gltf";
    tg3_parse_options options;
    tg3_parse_options_init(&options);
    tg3_error_stack errors;
    tg3_error_stack_init(&errors);
    tg3_model model;
    tg3_error_code code = tg3_parse_file(&model, &errors, path, (uint32_t)strlen(path), &options);
    if (code != TG3_OK) {
        for (uint32_t i = 0; i < errors.count; ++i) {
            fputs(errors.entries[i].message, stderr);
            fputs("\n", stderr);
        }
        tg3_error_stack_free(&errors);
        return 1;
    }
    printf("meshes: %u, nodes: %u\n", model.meshes_count, model.nodes_count);
    for (uint32_t i = 0; i < model.meshes_count; ++i) {
        const tg3_mesh *mesh = &model.meshes[i];
        printf("mesh %.*s: %u primitive(s)\n", (int)mesh->name.len, mesh->name.data,
               mesh->primitives_count);
    }
    for (uint32_t i = 0; i < model.nodes_count; ++i) {
        printf("node %.*s\n", (int)model.nodes[i].name.len, model.nodes[i].name.data);
    }

    // The image is a file beside the scene, which stb_image decodes.
    int status = 0;
    if (model.images_count > 0) {
        // `assets/` and the URI, as long as it fits.
        char image_path[256] = "assets/";
        const tg3_str *uri = &model.images[0].uri;
        size_t at = strlen(image_path);
        for (uint32_t i = 0; i < uri->len && at + 1 < sizeof image_path; ++i) {
            image_path[at++] = uri->data[i];
        }
        image_path[at] = '\0';
        int width = 0;
        int height = 0;
        int channels = 0;
        unsigned char *pixels = stbi_load(image_path, &width, &height, &channels, 3);
        if (pixels == NULL) {
            fputs(stbi_failure_reason(), stderr);
            fputs("\n", stderr);
            status = 1;
        } else {
            printf("image %dx%d, %d channels\n", width, height, channels);
            stbi_image_free(pixels);
        }
    }
    tg3_model_free(&model);
    tg3_error_stack_free(&errors);
    return status;
}

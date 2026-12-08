#include <box2d/box2d.h>
#include <stdio.h>

int main(void) {
    const b2Version version = b2GetVersion();
    printf("Box2D %d.%d.%d\n", version.major, version.minor, version.revision);

    // A box dropped onto the ground comes to rest on it.
    b2WorldDef world_def = b2DefaultWorldDef();
    world_def.gravity = (b2Vec2){0.0f, -10.0f};
    const b2WorldId world = b2CreateWorld(&world_def);

    b2BodyDef ground_def = b2DefaultBodyDef();
    ground_def.position = (b2Vec2){0.0f, -10.0f};
    const b2BodyId ground = b2CreateBody(world, &ground_def);
    const b2Polygon ground_box = b2MakeBox(50.0f, 10.0f);
    b2ShapeDef ground_shape = b2DefaultShapeDef();
    b2CreatePolygonShape(ground, &ground_shape, &ground_box);

    b2BodyDef box_def = b2DefaultBodyDef();
    box_def.type = b2_dynamicBody;
    box_def.position = (b2Vec2){0.0f, 4.0f};
    const b2BodyId box = b2CreateBody(world, &box_def);
    const b2Polygon box_shape = b2MakeBox(1.0f, 1.0f);
    b2ShapeDef box_shape_def = b2DefaultShapeDef();
    box_shape_def.density = 1.0f;
    b2CreatePolygonShape(box, &box_shape_def, &box_shape);

    for (int i = 0; i < 120; ++i) {
        b2World_Step(world, 1.0f / 60.0f, 4);
    }
    const b2Vec2 position = b2Body_GetPosition(box);
    printf("box at rest: %s\n", position.y > 0.9f && position.y < 1.1f ? "yes" : "no");

    b2DestroyWorld(world);
    return 0;
}

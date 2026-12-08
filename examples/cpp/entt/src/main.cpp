// Gives two entities a position, one of them a velocity too, moves every
// entity that has both by one step, and prints where each one is.
#include <cstdio>

#include <entt/entt.hpp>

namespace {

struct Position {
    int x;
    int y;
};

struct Velocity {
    int dx;
    int dy;
};

} // namespace

int main() {
    entt::registry registry;
    const entt::entity still = registry.create();
    registry.emplace<Position>(still, 1, 2);
    const entt::entity moving = registry.create();
    registry.emplace<Position>(moving, 3, 4);
    registry.emplace<Velocity>(moving, 10, 3);

    registry.view<Position, const Velocity>().each(
        [](Position& position, const Velocity& velocity) {
            position.x += velocity.dx;
            position.y += velocity.dy;
        });

    for (const entt::entity entity : {still, moving}) {
        const Position& position = registry.get<Position>(entity);
        std::printf("entity %u at (%d, %d)\n", static_cast<unsigned>(entt::to_entity(entity)),
                    position.x, position.y);
    }
    return 0;
}

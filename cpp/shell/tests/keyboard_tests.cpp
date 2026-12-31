#include "keyboard.hpp"

#include <cassert>

int main() {
    SDL_KeyboardEvent event{};
    event.keysym.sym = SDLK_RETURN;
    assert(apricus::shell::dom_key_from_sdl(event) == "Enter");
    event.keysym.sym = SDLK_SPACE;
    assert(apricus::shell::dom_key_from_sdl(event) == " ");
    event.keysym.sym = SDLK_a;
    event.keysym.mod = KMOD_NONE;
    assert(apricus::shell::dom_key_from_sdl(event) == "a");
    event.keysym.mod = KMOD_SHIFT;
    assert(apricus::shell::dom_key_from_sdl(event) == "A");
    return 0;
}

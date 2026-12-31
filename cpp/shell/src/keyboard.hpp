#pragma once

#include <SDL.h>

#include <string>

namespace apricus::shell {

inline std::string dom_key_from_sdl(const SDL_KeyboardEvent& event) {
    const SDL_Keycode key = event.keysym.sym;
    switch (key) {
    case SDLK_RETURN:
    case SDLK_KP_ENTER:
        return "Enter";
    case SDLK_SPACE:
        return " ";
    case SDLK_BACKSPACE:
        return "Backspace";
    case SDLK_TAB:
        return "Tab";
    case SDLK_ESCAPE:
        return "Escape";
    case SDLK_DELETE:
        return "Delete";
    case SDLK_LEFT:
        return "ArrowLeft";
    case SDLK_RIGHT:
        return "ArrowRight";
    case SDLK_UP:
        return "ArrowUp";
    case SDLK_DOWN:
        return "ArrowDown";
    case SDLK_HOME:
        return "Home";
    case SDLK_END:
        return "End";
    case SDLK_PAGEUP:
        return "PageUp";
    case SDLK_PAGEDOWN:
        return "PageDown";
    default:
        break;
    }
    if (key >= SDLK_a && key <= SDLK_z) {
        const auto letter = static_cast<char>('a' + key - SDLK_a);
        const bool shift = (event.keysym.mod & KMOD_SHIFT) != 0;
        return std::string(1, shift ? static_cast<char>(letter - 'a' + 'A') : letter);
    }
    const char* name = SDL_GetKeyName(key);
    return name == nullptr ? std::string() : std::string(name);
}

}

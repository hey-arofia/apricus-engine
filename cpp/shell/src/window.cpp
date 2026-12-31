#include "window.hpp"
#include "keyboard.hpp"

#include <SDL.h>

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <iomanip>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>

#include "apricus-ffi/src/lib.rs.h"
#include "apricus/gfx/pixel_buffer.hpp"
#include "apricus/gfx/renderer.hpp"

namespace apricus::shell {
namespace {

constexpr std::chrono::nanoseconds kFrameInterval(1'000'000'000 / 60);
constexpr std::chrono::milliseconds kBusyWaitThreshold(2);

[[noreturn]] void throw_sdl_error(const char* operation) {
    throw std::runtime_error(std::string(operation) + " failed: " + SDL_GetError());
}

struct SdlGuard {
    ~SdlGuard() {
        SDL_Quit();
    }
};

struct WindowDeleter {
    void operator()(SDL_Window* window) const noexcept {
        if (window != nullptr) {
            SDL_DestroyWindow(window);
        }
    }
};

struct RendererDeleter {
    void operator()(SDL_Renderer* renderer) const noexcept {
        if (renderer != nullptr) {
            SDL_DestroyRenderer(renderer);
        }
    }
};

struct TextureDeleter {
    void operator()(SDL_Texture* texture) const noexcept {
        if (texture != nullptr) {
            SDL_DestroyTexture(texture);
        }
    }
};

using WindowPtr = std::unique_ptr<SDL_Window, WindowDeleter>;
using RendererPtr = std::unique_ptr<SDL_Renderer, RendererDeleter>;
using TexturePtr = std::unique_ptr<SDL_Texture, TextureDeleter>;

void update_window_title(SDL_Window* window, const apricus_ffi::ViewportState& viewport) {
    std::ostringstream title;
    title << "Apricus | " << viewport.width() << 'x' << viewport.height() << " | scroll "
          << std::fixed << std::setprecision(1) << viewport.scroll_x() << ", "
          << viewport.scroll_y();
    const std::string text = title.str();
    SDL_SetWindowTitle(window, text.c_str());
}

void pace_frame(std::chrono::steady_clock::time_point& next_frame) {
    next_frame += kFrameInterval;
    const auto now = std::chrono::steady_clock::now();

    if (now > next_frame + kFrameInterval) {
        next_frame = now;
        return;
    }

    const auto remaining = next_frame - now;
    if (remaining > kBusyWaitThreshold) {
        const auto sleep_for = std::chrono::duration_cast<std::chrono::milliseconds>(
            remaining - kBusyWaitThreshold);
        if (sleep_for.count() > 0) {
            SDL_Delay(static_cast<Uint32>(sleep_for.count()));
        }
    }

    while (std::chrono::steady_clock::now() < next_frame) {
        std::this_thread::yield();
    }
}

SDL_Renderer* create_renderer(SDL_Window* window) {
    SDL_Renderer* renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_ACCELERATED);
    if (renderer == nullptr) {
        renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_SOFTWARE);
    }
    if (renderer == nullptr) {
        renderer = SDL_CreateRenderer(window, -1, 0);
    }
    return renderer;
}

TexturePtr create_frame_texture(SDL_Renderer* renderer, std::uint32_t width, std::uint32_t height) {
    TexturePtr texture(SDL_CreateTexture(
        renderer,
        SDL_PIXELFORMAT_RGBA32,
        SDL_TEXTUREACCESS_STREAMING,
        static_cast<int>(width),
        static_cast<int>(height)));
    if (!texture) {
        throw_sdl_error("SDL_CreateTexture");
    }
    return texture;
}

}

int run_window(const WindowOptions& options) {
    SDL_SetMainReady();
    if (SDL_Init(SDL_INIT_VIDEO) != 0) {
        throw_sdl_error("SDL_Init");
    }
    SdlGuard sdl_guard;
    SDL_SetHint(SDL_HINT_RENDER_VSYNC, "0");

    WindowPtr window(SDL_CreateWindow(
        "Apricus",
        SDL_WINDOWPOS_CENTERED,
        SDL_WINDOWPOS_CENTERED,
        static_cast<int>(options.width),
        static_cast<int>(options.height),
        SDL_WINDOW_RESIZABLE | SDL_WINDOW_SHOWN));
    if (!window) {
        throw_sdl_error("SDL_CreateWindow");
    }

    RendererPtr sdl_renderer(create_renderer(window.get()));
    if (!sdl_renderer) {
        throw_sdl_error("SDL_CreateRenderer");
    }

    auto viewport = apricus_ffi::new_viewport_state(options.width, options.height);
    update_window_title(window.get(), *viewport);

    auto page = apricus_ffi::new_page(
        rust::Str(options.html.data(), options.html.size()),
        rust::Str(options.base_url.data(), options.base_url.size()),
        options.width,
        options.height);

    auto renderer = std::make_unique<gfx::Renderer>(options.width, options.height);
    gfx::PixelBuffer pixels = renderer->render(page->page_render());
    TexturePtr texture = create_frame_texture(sdl_renderer.get(), options.width, options.height);

    bool texture_dirty = true;
    bool document_dirty = false;
    bool running = true;
    auto next_frame = std::chrono::steady_clock::now();

    while (running) {
        SDL_Event event{};
        while (SDL_PollEvent(&event) != 0) {
            switch (event.type) {
            case SDL_QUIT:
                running = false;
                break;
            case SDL_KEYDOWN:
                if (event.key.keysym.sym == SDLK_ESCAPE && event.key.repeat == 0) {
                    running = false;
                } else if (event.key.repeat == 0) {
                    const std::string key = dom_key_from_sdl(event.key);
                    page->page_key(rust::Str(key.data(), key.size()));
                    document_dirty = true;
                }
                break;
            case SDL_WINDOWEVENT:
                if (event.window.event == SDL_WINDOWEVENT_SIZE_CHANGED) {
                    const auto new_width =
                        static_cast<std::uint32_t>(std::max(event.window.data1, 0));
                    const auto new_height =
                        static_cast<std::uint32_t>(std::max(event.window.data2, 0));
                    if (new_width == 0 || new_height == 0) {
                        break;
                    }

                    viewport->on_resize(new_width, new_height);
                    page->page_resize(new_width, new_height);
                    renderer = std::make_unique<gfx::Renderer>(new_width, new_height);
                    texture = create_frame_texture(sdl_renderer.get(), new_width, new_height);
                    document_dirty = true;
                    update_window_title(window.get(), *viewport);
                }
                break;
            case SDL_MOUSEBUTTONDOWN:
                if (event.button.button == SDL_BUTTON_LEFT) {
                    page->page_click(
                        static_cast<float>(event.button.x),
                        static_cast<float>(event.button.y));
                    document_dirty = true;
                }
                break;
            case SDL_MOUSEWHEEL: {
                float delta_y = event.wheel.preciseY;
                if (event.wheel.direction == SDL_MOUSEWHEEL_FLIPPED) {
                    delta_y = -delta_y;
                }
                if (delta_y < 0.0F) {
                    viewport->on_scroll(0.0F, -delta_y);
                    page->page_scroll(0.0F, -delta_y);
                    document_dirty = true;
                    update_window_title(window.get(), *viewport);
                }
                break;
            }
            default:
                break;
            }
        }

        if (!running) {
            break;
        }

        if (page->page_poll()) {
            document_dirty = true;
        }

        if (document_dirty) {
            pixels = renderer->render(page->page_render());
            document_dirty = false;
            texture_dirty = true;
        }

        if (texture_dirty) {
            if (SDL_UpdateTexture(
                    texture.get(),
                    nullptr,
                    pixels.data(),
                    static_cast<int>(pixels.stride()))
                != 0) {
                throw_sdl_error("SDL_UpdateTexture");
            }
            texture_dirty = false;
        }

        SDL_SetRenderDrawColor(sdl_renderer.get(), 0, 0, 0, 255);
        SDL_RenderClear(sdl_renderer.get());
        if (SDL_RenderCopy(sdl_renderer.get(), texture.get(), nullptr, nullptr) != 0) {
            throw_sdl_error("SDL_RenderCopy");
        }
        SDL_RenderPresent(sdl_renderer.get());

        pace_frame(next_frame);
    }

    return 0;
}

}

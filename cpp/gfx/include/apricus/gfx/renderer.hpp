#pragma once

#include <cstdint>

#include "apricus-ffi/src/lib.rs.h"
#include "apricus/gfx/pixel_buffer.hpp"

namespace apricus::gfx {

class Renderer {
public:
    Renderer(std::uint32_t width, std::uint32_t height);

    [[nodiscard]] PixelBuffer render(const apricus_ffi::DisplayList& display_list) const;
    [[nodiscard]] std::uint32_t width() const noexcept;
    [[nodiscard]] std::uint32_t height() const noexcept;

private:
    std::uint32_t width_;
    std::uint32_t height_;
};

}

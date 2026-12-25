#pragma once

#include <filesystem>
#include <string>

#include "apricus/gfx/pixel_buffer.hpp"

namespace apricus::gfx {

[[nodiscard]] bool write_png(
    const std::filesystem::path& path,
    const PixelBuffer& buffer,
    std::string& error);

}

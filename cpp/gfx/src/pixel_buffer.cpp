#include "apricus/gfx/pixel_buffer.hpp"

#include <limits>
#include <stdexcept>

namespace apricus::gfx {

PixelBuffer::PixelBuffer(std::uint32_t width, std::uint32_t height)
    : width_(width), height_(height) {
    if (width == 0 || height == 0) {
        throw std::invalid_argument("pixel buffer dimensions must be positive");
    }

    const std::size_t max_size = std::numeric_limits<std::size_t>::max();
    if (static_cast<std::size_t>(width) > max_size / 4 / height) {
        throw std::length_error("pixel buffer dimensions are too large");
    }

    pixels_.resize(static_cast<std::size_t>(width) * static_cast<std::size_t>(height) * 4);
}

std::uint32_t PixelBuffer::width() const noexcept {
    return width_;
}

std::uint32_t PixelBuffer::height() const noexcept {
    return height_;
}

std::size_t PixelBuffer::stride() const noexcept {
    return static_cast<std::size_t>(width_) * 4;
}

std::size_t PixelBuffer::size_in_bytes() const noexcept {
    return pixels_.size();
}

std::uint8_t* PixelBuffer::data() noexcept {
    return pixels_.data();
}

const std::uint8_t* PixelBuffer::data() const noexcept {
    return pixels_.data();
}

}

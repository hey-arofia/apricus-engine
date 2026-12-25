#pragma once

#include <cstddef>
#include <cstdint>
#include <vector>

namespace apricus::gfx {

class PixelBuffer {
public:
    PixelBuffer(std::uint32_t width, std::uint32_t height);

    [[nodiscard]] std::uint32_t width() const noexcept;
    [[nodiscard]] std::uint32_t height() const noexcept;
    [[nodiscard]] std::size_t stride() const noexcept;
    [[nodiscard]] std::size_t size_in_bytes() const noexcept;
    [[nodiscard]] std::uint8_t* data() noexcept;
    [[nodiscard]] const std::uint8_t* data() const noexcept;

private:
    std::uint32_t width_;
    std::uint32_t height_;
    std::vector<std::uint8_t> pixels_;
};

}

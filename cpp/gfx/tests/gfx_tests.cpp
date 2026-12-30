#include <array>
#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

#include "apricus-ffi/src/lib.rs.h"
#include "apricus/gfx/pixel_buffer.hpp"
#include "apricus/gfx/png_writer.hpp"
#include "apricus/gfx/renderer.hpp"

namespace {

using apricus::gfx::PixelBuffer;
using apricus::gfx::Renderer;

void require(bool condition, const char* message) {
    if (!condition) {
        throw std::runtime_error(message);
    }
}

void require_pixel(
    const PixelBuffer& buffer,
    std::uint32_t x,
    std::uint32_t y,
    std::uint8_t red,
    std::uint8_t green,
    std::uint8_t blue,
    std::uint8_t alpha,
    const char* message) {
    const std::size_t offset =
        static_cast<std::size_t>(y) * buffer.stride() + static_cast<std::size_t>(x) * 4;
    const std::uint8_t* pixel = buffer.data() + offset;
    const bool matches = pixel[0] == red && pixel[1] == green && pixel[2] == blue
        && pixel[3] == alpha;
    if (!matches) {
        std::string detail = message;
        detail += " at (" + std::to_string(x) + ", " + std::to_string(y) + ") got ("
            + std::to_string(pixel[0]) + ", " + std::to_string(pixel[1]) + ", "
            + std::to_string(pixel[2]) + ", " + std::to_string(pixel[3]) + ")";
        throw std::runtime_error(detail);
    }
}

apricus_ffi::DisplayCommand make_fill_command() {
    apricus_ffi::DisplayCommand command{};
    command.tag = apricus_ffi::DisplayCommandTag::FillRect;
    command.fill_rect.rect = apricus_ffi::Rect{20.0F, 30.0F, 100.0F, 50.0F};
    command.fill_rect.color = apricus_ffi::Color{220, 40, 40, 255};
    return command;
}

apricus_ffi::DisplayCommand make_border_command() {
    apricus_ffi::DisplayCommand command{};
    command.tag = apricus_ffi::DisplayCommandTag::DrawBorder;
    command.draw_border.rect = apricus_ffi::Rect{20.0F, 30.0F, 100.0F, 50.0F};
    command.draw_border.color = apricus_ffi::Color{20, 60, 220, 255};
    command.draw_border.thickness = 5.0F;
    return command;
}

apricus_ffi::DisplayCommand make_triangle_path_command() {
    apricus_ffi::DisplayCommand command{};
    command.tag = apricus_ffi::DisplayCommandTag::FillPath;
    command.fill_path.points.push_back(apricus_ffi::Point{10.0F, 10.0F});
    command.fill_path.points.push_back(apricus_ffi::Point{90.0F, 10.0F});
    command.fill_path.points.push_back(apricus_ffi::Point{50.0F, 90.0F});
    command.fill_path.contours.push_back(0);
    command.fill_path.color = apricus_ffi::Color{30, 160, 60, 255};
    return command;
}

apricus_ffi::DisplayCommand make_image_command() {
    apricus_ffi::DisplayCommand command{};
    command.tag = apricus_ffi::DisplayCommandTag::DrawImage;
    command.draw_image.rect = apricus_ffi::Rect{10.0F, 10.0F, 20.0F, 20.0F};
    command.draw_image.pixel_width = 1;
    command.draw_image.pixel_height = 1;
    command.draw_image.pixels.push_back(220);
    command.draw_image.pixels.push_back(30);
    command.draw_image.pixels.push_back(40);
    command.draw_image.pixels.push_back(255);
    return command;
}

void test_render_html_document() {
    const std::string html =
        "<!doctype html><body style=\"margin: 0\"><div style=\"background-color: rgb(220, 40, "
        "40); width: 100px; height: 50px; margin-left: 20px; margin-top: 30px;\"></div>";
    const apricus_ffi::DisplayList display_list =
        apricus_ffi::render_html(rust::Str(html.data(), html.size()), 200, 140, 0.0F, 0.0F);
    const Renderer renderer(200, 140);
    const PixelBuffer pixels = renderer.render(display_list);

    require(pixels.width() == 200, "unexpected buffer width");
    require(pixels.height() == 140, "unexpected buffer height");
    require(pixels.size_in_bytes() == 200U * 140U * 4U, "unexpected buffer size");

    require_pixel(pixels, 0, 0, 255, 255, 255, 255, "background pixel");
    require_pixel(pixels, 19, 30, 255, 255, 255, 255, "pixel left of document box");
    require_pixel(pixels, 20, 30, 220, 40, 40, 255, "top-left document box pixel");
    require_pixel(pixels, 119, 79, 220, 40, 40, 255, "bottom-right document box pixel");
    require_pixel(pixels, 120, 79, 255, 255, 255, 255, "pixel right of document box");
    require_pixel(pixels, 20, 80, 255, 255, 255, 255, "pixel below document box");
}

void test_fill_rect_and_inside_border() {
    apricus_ffi::DisplayList display_list{};
    display_list.commands.push_back(make_fill_command());
    display_list.commands.push_back(make_border_command());

    const Renderer renderer(200, 140);
    const PixelBuffer pixels = renderer.render(display_list);

    require_pixel(pixels, 0, 0, 255, 255, 255, 255, "background outside shapes");
    require_pixel(pixels, 20, 30, 20, 60, 220, 255, "outer border corner");
    require_pixel(pixels, 22, 32, 20, 60, 220, 255, "inside border thickness");
    require_pixel(pixels, 60, 50, 220, 40, 40, 255, "fill rect interior");
    require_pixel(pixels, 118, 50, 20, 60, 220, 255, "right border edge");
    require_pixel(pixels, 121, 50, 255, 255, 255, 255, "outside right of border");
}

void test_fill_path_renders_triangle() {
    apricus_ffi::DisplayList display_list{};
    display_list.commands.push_back(make_triangle_path_command());

    const Renderer renderer(100, 100);
    const PixelBuffer pixels = renderer.render(display_list);

    require_pixel(pixels, 50, 30, 30, 160, 60, 255, "triangle interior");
    require_pixel(pixels, 5, 5, 255, 255, 255, 255, "outside triangle");
    require_pixel(pixels, 50, 95, 255, 255, 255, 255, "below triangle");
}

void test_draw_image_scales_pixels() {
    apricus_ffi::DisplayList display_list{};
    display_list.commands.push_back(make_image_command());

    const Renderer renderer(40, 40);
    const PixelBuffer pixels = renderer.render(display_list);

    require_pixel(pixels, 5, 5, 255, 255, 255, 255, "outside image");
    require_pixel(pixels, 15, 15, 220, 30, 40, 255, "inside image");
    require_pixel(pixels, 28, 28, 220, 30, 40, 255, "scaled image corner");
    require_pixel(pixels, 31, 31, 255, 255, 255, 255, "outside scaled image");
}

void test_png_export_writes_rgba_png() {
    const std::string html =
        "<!doctype html><body style=\"margin: 0\"><div style=\"background-color: rgb(220, 40, "
        "40); width: 32px; height: 32px;\"></div>";
    const apricus_ffi::DisplayList display_list =
        apricus_ffi::render_html(rust::Str(html.data(), html.size()), 64, 64, 0.0F, 0.0F);
    const Renderer renderer(64, 64);
    const PixelBuffer pixels = renderer.render(display_list);
    const std::filesystem::path output =
        std::filesystem::temp_directory_path() / "apricus_gfx_tests.png";

    std::string error;
    require(apricus::gfx::write_png(output, pixels, error), "png writer failed");

    std::array<unsigned char, 8> signature{};
    std::ifstream file(output, std::ios::binary);
    file.read(reinterpret_cast<char*>(signature.data()), static_cast<std::streamsize>(signature.size()));
    const std::array<unsigned char, 8> expected{0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A};
    require(file.gcount() == 8 && signature == expected, "invalid png signature");
    file.close();

    std::error_code remove_error;
    std::filesystem::remove(output, remove_error);
}

}

int main() {
    try {
        test_render_html_document();
        test_fill_rect_and_inside_border();
        test_fill_path_renders_triangle();
        test_draw_image_scales_pixels();
        test_png_export_writes_rgba_png();
        std::cout << "apricus_gfx_tests: all tests passed\n";
        return 0;
    } catch (const std::exception& error) {
        std::cerr << "apricus_gfx_tests: " << error.what() << '\n';
        return 1;
    }
}

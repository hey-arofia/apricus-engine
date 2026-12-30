#include "apricus/gfx/renderer.hpp"

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <limits>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

#include <cairo.h>

namespace apricus::gfx {
namespace {

struct SurfaceDeleter {
    void operator()(cairo_surface_t* surface) const noexcept {
        if (surface != nullptr) {
            cairo_surface_destroy(surface);
        }
    }
};

struct ContextDeleter {
    void operator()(cairo_t* context) const noexcept {
        if (context != nullptr) {
            cairo_destroy(context);
        }
    }
};

using SurfacePtr = std::unique_ptr<cairo_surface_t, SurfaceDeleter>;
using ContextPtr = std::unique_ptr<cairo_t, ContextDeleter>;

double unit_channel(std::uint8_t value) noexcept {
    return static_cast<double>(value) / 255.0;
}

void apply_color(cairo_t* context, const apricus_ffi::Color& color) {
    cairo_set_source_rgba(
        context,
        unit_channel(color.r),
        unit_channel(color.g),
        unit_channel(color.b),
        unit_channel(color.a));
}

bool is_drawable(const apricus_ffi::Rect& rect) noexcept {
    return std::isfinite(rect.x) && std::isfinite(rect.y) && std::isfinite(rect.width)
        && std::isfinite(rect.height) && rect.width > 0.0F && rect.height > 0.0F;
}

void paint_fill_rect(cairo_t* context, const apricus_ffi::FillRect& command) {
    if (!is_drawable(command.rect)) {
        return;
    }

    apply_color(context, command.color);
    cairo_rectangle(
        context,
        command.rect.x,
        command.rect.y,
        command.rect.width,
        command.rect.height);
    cairo_fill(context);
}

void paint_draw_border(cairo_t* context, const apricus_ffi::DrawBorder& command) {
    if (!is_drawable(command.rect) || !std::isfinite(command.thickness)
        || command.thickness <= 0.0F) {
        return;
    }

    const double x = command.rect.x;
    const double y = command.rect.y;
    const double width = command.rect.width;
    const double height = command.rect.height;
    const double thickness = std::min(
        static_cast<double>(command.thickness),
        std::min(width, height) / 2.0);

    apply_color(context, command.color);
    if (width > thickness * 2.0 && height > thickness * 2.0) {
        cairo_rectangle(context, x, y, width, height);
        cairo_rectangle(
            context,
            x + thickness,
            y + thickness,
            width - thickness * 2.0,
            height - thickness * 2.0);
        cairo_set_fill_rule(context, CAIRO_FILL_RULE_EVEN_ODD);
        cairo_fill(context);
        cairo_set_fill_rule(context, CAIRO_FILL_RULE_WINDING);
        return;
    }

    cairo_rectangle(context, x, y, width, height);
    cairo_fill(context);
}

void paint_draw_text(cairo_t* context, const apricus_ffi::DrawText& command) {
    if (!std::isfinite(command.x) || !std::isfinite(command.y) || command.font_size <= 0.0F
        || !std::isfinite(command.font_size) || command.text.empty()) {
        return;
    }

    const std::string text(command.text);
    apply_color(context, command.color);
    cairo_select_font_face(
        context,
        "sans-serif",
        CAIRO_FONT_SLANT_NORMAL,
        CAIRO_FONT_WEIGHT_NORMAL);
    cairo_set_font_size(context, command.font_size);
    cairo_move_to(context, command.x, command.y);
    cairo_show_text(context, text.c_str());
}

void paint_fill_path(cairo_t* context, const apricus_ffi::FillPath& command) {
    if (command.points.size() < 3) {
        return;
    }

    for (const apricus_ffi::Point& point : command.points) {
        if (!std::isfinite(point.x) || !std::isfinite(point.y)) {
            return;
        }
    }

    std::vector<std::uint32_t> starts;
    if (command.contours.empty()) {
        starts.push_back(0);
    } else {
        for (std::uint32_t start : command.contours) {
            if (start < command.points.size()) {
                starts.push_back(start);
            }
        }
    }

    apply_color(context, command.color);
    cairo_set_fill_rule(context, CAIRO_FILL_RULE_WINDING);
    bool any_drawn = false;
    for (const std::uint32_t start : starts) {
        const apricus_ffi::Point& first = command.points[start];
        cairo_move_to(context, first.x, first.y);
        for (std::uint32_t index = start + 1; index < command.points.size(); ++index) {
            const apricus_ffi::Point& point = command.points[index];
            cairo_line_to(context, point.x, point.y);
        }
        cairo_close_path(context);
        any_drawn = true;
    }
    if (any_drawn) {
        cairo_fill(context);
    }
    cairo_set_fill_rule(context, CAIRO_FILL_RULE_WINDING);
}

void paint_draw_image(cairo_t* context, const apricus_ffi::DrawImage& command) {
    if (!is_drawable(command.rect) || command.pixel_width == 0 || command.pixel_height == 0) {
        return;
    }
    const std::size_t pixel_count =
        static_cast<std::size_t>(command.pixel_width) * command.pixel_height;
    if (command.pixels.size() < pixel_count * 4U) {
        return;
    }

    SurfacePtr surface(cairo_image_surface_create(
        CAIRO_FORMAT_ARGB32,
        static_cast<int>(command.pixel_width),
        static_cast<int>(command.pixel_height)));
    if (cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) {
        return;
    }
    std::uint8_t* destination = cairo_image_surface_get_data(surface.get());
    const int stride = cairo_image_surface_get_stride(surface.get());
    const std::uint8_t* source = command.pixels.data();
    for (std::uint32_t row = 0; row < command.pixel_height; ++row) {
        std::uint8_t* output = destination + static_cast<std::size_t>(row) * stride;
        for (std::uint32_t column = 0; column < command.pixel_width; ++column) {
            const std::uint8_t* pixel = source + (static_cast<std::size_t>(row) * command.pixel_width + column) * 4U;
            const unsigned alpha = pixel[3];
            const std::uint8_t red = static_cast<std::uint8_t>((pixel[0] * alpha + 127U) / 255U);
            const std::uint8_t green = static_cast<std::uint8_t>((pixel[1] * alpha + 127U) / 255U);
            const std::uint8_t blue = static_cast<std::uint8_t>((pixel[2] * alpha + 127U) / 255U);
            std::uint8_t* target = output + static_cast<std::size_t>(column) * 4U;
            if constexpr (std::endian::native == std::endian::little) {
                target[0] = blue;
                target[1] = green;
                target[2] = red;
                target[3] = static_cast<std::uint8_t>(alpha);
            } else {
                target[0] = static_cast<std::uint8_t>(alpha);
                target[1] = red;
                target[2] = green;
                target[3] = blue;
            }
        }
    }
    cairo_surface_mark_dirty(surface.get());

    cairo_save(context);
    cairo_translate(context, command.rect.x, command.rect.y);
    cairo_scale(
        context,
        static_cast<double>(command.rect.width) / command.pixel_width,
        static_cast<double>(command.rect.height) / command.pixel_height);
    cairo_set_source_surface(context, surface.get(), 0.0, 0.0);
    cairo_pattern_set_filter(cairo_get_source(context), CAIRO_FILTER_BILINEAR);
    cairo_pattern_set_extend(cairo_get_source(context), CAIRO_EXTEND_PAD);
    cairo_rectangle(context, 0.0, 0.0, command.pixel_width, command.pixel_height);
    cairo_fill(context);
    cairo_restore(context);
}

std::uint8_t unpremultiply(std::uint8_t channel, std::uint8_t alpha) noexcept {
    if (alpha == 0) {
        return 0;
    }

    const unsigned value =
        (static_cast<unsigned>(channel) * 255U + static_cast<unsigned>(alpha) / 2U)
        / static_cast<unsigned>(alpha);
    return static_cast<std::uint8_t>(std::min(value, 255U));
}

void copy_argb32_to_rgba(cairo_surface_t* surface, PixelBuffer& target) {
    const std::uint8_t* source =
        static_cast<const std::uint8_t*>(cairo_image_surface_get_data(surface));
    if (source == nullptr) {
        throw std::runtime_error("cairo image surface has no pixel data");
    }

    const int source_stride = cairo_image_surface_get_stride(surface);
    std::uint8_t* destination = target.data();

    for (std::uint32_t row = 0; row < target.height(); ++row) {
        const std::uint8_t* source_row =
            source + static_cast<std::size_t>(row) * static_cast<std::size_t>(source_stride);
        std::uint8_t* destination_row =
            destination + static_cast<std::size_t>(row) * target.stride();

        for (std::uint32_t column = 0; column < target.width(); ++column) {
            const std::uint8_t* pixel = source_row + static_cast<std::size_t>(column) * 4;
            std::uint8_t alpha = 0;
            std::uint8_t red = 0;
            std::uint8_t green = 0;
            std::uint8_t blue = 0;

            if constexpr (std::endian::native == std::endian::little) {
                blue = pixel[0];
                green = pixel[1];
                red = pixel[2];
                alpha = pixel[3];
            } else {
                alpha = pixel[0];
                red = pixel[1];
                green = pixel[2];
                blue = pixel[3];
            }

            std::uint8_t* output = destination_row + static_cast<std::size_t>(column) * 4;
            output[0] = unpremultiply(red, alpha);
            output[1] = unpremultiply(green, alpha);
            output[2] = unpremultiply(blue, alpha);
            output[3] = alpha;
        }
    }
}

}

Renderer::Renderer(std::uint32_t width, std::uint32_t height)
    : width_(width), height_(height) {
    const std::uint32_t max_dimension =
        static_cast<std::uint32_t>(std::numeric_limits<int>::max());
    if (width == 0 || height == 0 || width > max_dimension || height > max_dimension) {
        throw std::invalid_argument("render dimensions must be positive and fit in an int");
    }
}

PixelBuffer Renderer::render(const apricus_ffi::DisplayList& display_list) const {
    SurfacePtr surface(cairo_image_surface_create(
        CAIRO_FORMAT_ARGB32,
        static_cast<int>(width_),
        static_cast<int>(height_)));
    const cairo_status_t surface_status = cairo_surface_status(surface.get());
    if (surface_status != CAIRO_STATUS_SUCCESS) {
        throw std::runtime_error(
            std::string("failed to create cairo image surface: ")
            + cairo_status_to_string(surface_status));
    }

    ContextPtr context(cairo_create(surface.get()));
    const cairo_status_t context_status = cairo_status(context.get());
    if (context_status != CAIRO_STATUS_SUCCESS) {
        throw std::runtime_error(
            std::string("failed to create cairo context: ")
            + cairo_status_to_string(context_status));
    }

    cairo_set_source_rgb(context.get(), 1.0, 1.0, 1.0);
    cairo_paint(context.get());

    for (const apricus_ffi::DisplayCommand& command : display_list.commands) {
        switch (command.tag) {
        case apricus_ffi::DisplayCommandTag::FillRect:
            paint_fill_rect(context.get(), command.fill_rect);
            break;
        case apricus_ffi::DisplayCommandTag::DrawBorder:
            paint_draw_border(context.get(), command.draw_border);
            break;
        case apricus_ffi::DisplayCommandTag::DrawText:
            paint_draw_text(context.get(), command.draw_text);
            break;
        case apricus_ffi::DisplayCommandTag::FillPath:
            paint_fill_path(context.get(), command.fill_path);
            break;
        case apricus_ffi::DisplayCommandTag::DrawImage:
            paint_draw_image(context.get(), command.draw_image);
            break;
        default:
            break;
        }
    }

    const cairo_status_t draw_status = cairo_status(context.get());
    if (draw_status != CAIRO_STATUS_SUCCESS) {
        throw std::runtime_error(
            std::string("cairo failed while rendering: ") + cairo_status_to_string(draw_status));
    }

    cairo_surface_flush(surface.get());
    PixelBuffer pixels(width_, height_);
    copy_argb32_to_rgba(surface.get(), pixels);
    return pixels;
}

std::uint32_t Renderer::width() const noexcept {
    return width_;
}

std::uint32_t Renderer::height() const noexcept {
    return height_;
}

}

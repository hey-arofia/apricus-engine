#include "apricus/gfx/png_writer.hpp"

#include <cstdio>
#include <limits>

#include <png.h>

namespace apricus::gfx {
namespace {

FILE* open_output_file(const std::filesystem::path& path) {
#ifdef _WIN32
    return _wfopen(path.c_str(), L"wb");
#else
    return std::fopen(path.c_str(), "wb");
#endif
}

}

bool write_png(
    const std::filesystem::path& path,
    const PixelBuffer& buffer,
    std::string& error) {
    if (buffer.stride() > static_cast<std::size_t>(std::numeric_limits<png_int_32>::max())) {
        error = "pixel buffer row is too wide to encode as PNG";
        return false;
    }

    png_image image{};
    image.version = PNG_IMAGE_VERSION;
    image.width = buffer.width();
    image.height = buffer.height();
    image.format = PNG_FORMAT_RGBA;

    FILE* file = open_output_file(path);
    if (file == nullptr) {
        error = "could not open output file";
        return false;
    }

    const int result = png_image_write_to_stdio(
        &image,
        file,
        0,
        buffer.data(),
        static_cast<png_int_32>(buffer.stride()),
        nullptr);
    std::fclose(file);

    if (result == 0) {
        error = image.message;
        return false;
    }

    error.clear();
    return true;
}

}

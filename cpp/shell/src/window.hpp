#pragma once

#include <cstdint>
#include <string>

namespace apricus::shell {

struct WindowOptions {
    std::uint32_t width;
    std::uint32_t height;
    std::string html;
};

int run_window(const WindowOptions& options);

}

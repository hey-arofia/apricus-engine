#pragma once

#include <cstdint>

namespace apricus::shell {

struct WindowOptions {
    std::uint32_t width;
    std::uint32_t height;
};

int run_window(const WindowOptions& options);

}

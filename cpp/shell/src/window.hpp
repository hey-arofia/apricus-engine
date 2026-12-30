#pragma once

#include <cstdint>
#include <string>

namespace apricus::shell {

struct WindowOptions {
    std::uint32_t width;
    std::uint32_t height;
    std::string html;
    std::string base_url;
};

int run_window(const WindowOptions& options);

}

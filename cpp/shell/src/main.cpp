#include <charconv>
#include <cstdint>
#include <exception>
#include <fstream>
#include <iostream>
#include <iterator>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "apricus-ffi/src/lib.rs.h"
#include "apricus/gfx/png_writer.hpp"
#include "apricus/gfx/renderer.hpp"
#include "window.hpp"

namespace {

constexpr std::uint32_t kDefaultWidth = 800;
constexpr std::uint32_t kDefaultHeight = 600;
constexpr std::uint32_t kMaxDimension = 16384;

enum class Mode {
    Headless,
    Window,
    DumpDom,
};

enum class ParseStatus {
    Ok,
    Help,
    Error,
};

struct Options {
    Mode mode = Mode::Headless;
    bool mode_set = false;
    std::string output_path;
    std::string input_path;
    std::uint32_t width = kDefaultWidth;
    std::uint32_t height = kDefaultHeight;
};

struct ParseOutcome {
    ParseStatus status = ParseStatus::Ok;
    Options options;
    std::string error;
};

void print_usage(std::ostream& stream) {
    stream << "Apricus shell\n\n"
           << "Usage:\n"
           << "  apricus --headless <out.png> [--width <px>] [--height <px>]\n"
           << "  apricus --window [--width <px>] [--height <px>]\n"
           << "  apricus --dump-dom <file.html>\n\n"
           << "Options:\n"
           << "  --headless <out.png>  Render the stub display list to a PNG file\n"
           << "  --window              Open a resizable 60 FPS preview window\n"
           << "  --dump-dom <file.html>  Print the parsed DOM tree\n"
           << "  --width <px>          Viewport width (default: 800, max: 16384)\n"
           << "  --height <px>         Viewport height (default: 600, max: 16384)\n"
           << "  -h, --help            Show this help message\n";
}

bool parse_dimension(std::string_view text, std::uint32_t& value) {
    const char* begin = text.data();
    const char* end = begin + text.size();
    std::uint32_t parsed = 0;
    const std::from_chars_result result = std::from_chars(begin, end, parsed);

    if (result.ec != std::errc{} || result.ptr != end || parsed == 0
        || parsed > kMaxDimension) {
        return false;
    }

    value = parsed;
    return true;
}

ParseOutcome parse_options(int argc, char** argv) {
    ParseOutcome outcome;
    Options& options = outcome.options;

    auto fail = [&](std::string message) {
        outcome.status = ParseStatus::Error;
        outcome.error = std::move(message);
    };

    for (int index = 1; index < argc; ++index) {
        const std::string_view argument(argv[index]);

        auto take_value = [&](std::string_view flag, std::optional<std::string_view>& value) {
            if (index + 1 >= argc) {
                fail("missing value for " + std::string(flag));
                return false;
            }
            ++index;
            value = std::string_view(argv[index]);
            return true;
        };

        if (argument == "--help" || argument == "-h") {
            outcome.status = ParseStatus::Help;
            return outcome;
        }

        if (argument == "--headless") {
            std::optional<std::string_view> value;
            if (!take_value(argument, value)) {
                break;
            }
            if (options.mode_set) {
                fail("only one of --headless, --window, or --dump-dom may be specified");
                break;
            }
            if (value->empty()) {
                fail("missing output path for --headless");
                break;
            }
            options.mode = Mode::Headless;
            options.mode_set = true;
            options.output_path = std::string(*value);
            continue;
        }

        if (argument == "--window") {
            if (options.mode_set) {
                fail("only one of --headless, --window, or --dump-dom may be specified");
                break;
            }
            options.mode = Mode::Window;
            options.mode_set = true;
            continue;
        }

        if (argument == "--dump-dom") {
            std::optional<std::string_view> value;
            if (!take_value(argument, value)) {
                break;
            }
            if (options.mode_set) {
                fail("only one of --headless, --window, or --dump-dom may be specified");
                break;
            }
            if (value->empty()) {
                fail("missing input path for --dump-dom");
                break;
            }
            options.mode = Mode::DumpDom;
            options.mode_set = true;
            options.input_path = std::string(*value);
            continue;
        }

        if (argument == "--width" || argument == "--height") {
            std::optional<std::string_view> value;
            if (!take_value(argument, value)) {
                break;
            }
            std::uint32_t parsed = 0;
            if (!parse_dimension(*value, parsed)) {
                fail("invalid value for " + std::string(argument) + ": '" + std::string(*value)
                     + "'");
                break;
            }
            if (argument == "--width") {
                options.width = parsed;
            } else {
                options.height = parsed;
            }
            continue;
        }

        fail("unknown argument: '" + std::string(argument) + "'");
        break;
    }

    if (outcome.status != ParseStatus::Ok) {
        return outcome;
    }

    if (!options.mode_set) {
        fail("missing mode; use --headless <out.png>, --window, or --dump-dom <file.html>");
    }

    return outcome;
}

int run_headless(const Options& options) {
    const apricus_ffi::DisplayList display_list = apricus_ffi::render_stub();
    const apricus::gfx::Renderer renderer(options.width, options.height);
    const apricus::gfx::PixelBuffer pixels = renderer.render(display_list);

    std::string error;
    if (!apricus::gfx::write_png(options.output_path, pixels, error)) {
        std::cerr << "apricus: failed to write '" << options.output_path << "': " << error
                  << '\n';
        return 1;
    }

    return 0;
}

int run_dump_dom(const Options& options) {
    std::ifstream input(options.input_path, std::ios::binary);
    if (!input) {
        std::cerr << "apricus: failed to open '" << options.input_path << "' for reading\n";
        return 1;
    }

    const std::string html((std::istreambuf_iterator<char>(input)),
                           std::istreambuf_iterator<char>());
    if (input.bad()) {
        std::cerr << "apricus: failed to read '" << options.input_path << "'\n";
        return 1;
    }

    const rust::String dump = apricus_ffi::dump_dom(rust::Str(html.data(), html.size()));
    std::cout.write(dump.data(), static_cast<std::streamsize>(dump.size()));
    return 0;
}

}

int main(int argc, char** argv) {
    const ParseOutcome outcome = parse_options(argc, argv);

    if (outcome.status == ParseStatus::Help) {
        print_usage(std::cout);
        return 0;
    }

    if (outcome.status == ParseStatus::Error) {
        std::cerr << "apricus: " << outcome.error << "\n\n";
        print_usage(std::cerr);
        return 2;
    }

    try {
        if (outcome.options.mode == Mode::Headless) {
            return run_headless(outcome.options);
        }
        if (outcome.options.mode == Mode::DumpDom) {
            return run_dump_dom(outcome.options);
        }

        return apricus::shell::run_window(apricus::shell::WindowOptions{
            outcome.options.width,
            outcome.options.height,
        });
    } catch (const std::exception& error) {
        std::cerr << "apricus: " << error.what() << '\n';
        return 1;
    }
}

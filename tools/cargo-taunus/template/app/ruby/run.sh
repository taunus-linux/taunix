#!/bin/sh
# Runs {title} with the Taunus Ruby SDK of the checkout on the load path (on the device it is
# installed already). Needs libtaunus_ui.so: `cargo build --release -p taunus-ui` in the checkout,
# or TAUNUS_UI_LIB=<path>.
exec ruby -I"{sdk_ruby_lib}" "$(dirname "$0")/app.rb" "$@"

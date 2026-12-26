//! `tdt help`.
pub(crate) const USAGE: &str = "\
tdt - Taunus debug tool

usage: tdt [-H host[:port]] [--root] <command>

  --root                        run as root: connects to the root daemon (needs Settings > \
Developer > Rooted
                                debugging); without it every command runs as the device's user. \
`tdt --root` alone
                                opens a root shell.

  devices                       is the device reachable, developer mode on, this computer allowed?
  shell [command...]            interactive shell on the device; with a command: run it (exit \
status passes through)
  ui <args...>                  taunus-shell control command, e.g. `tdt ui --home`, `tdt ui \
--recents`, `tdt ui --state`
  push <local>... <remote>      copy files/directories to the device (a directory is copied \
recursively; a remote
                                that is a directory, or ends in `/`, receives the items under \
their own names)
  pull <remote>... [local]      copy files/directories from the device (default: current directory)
  screenshot [file]             PNG screenshot (default screenshot-<time>.png; `-` = stdout)
  layout [-a app] [file]        the visible Slint windows as Slint-like markup with the values on \
screen (texts,
                                colours, positions); -a: only apps whose name contains this (e.g. \
settings);
                                default: print it, with a file: save it there
  tap <x> <y> [hold-ms]         touch
  swipe <x1> <y1> <x2> <y2> [ms]
  press <key>                   a remote's key, through labwc as if pressed: up down left right \
ok back home menu
                                vol-up vol-down mute power
  type [-s] [-e] [text]         type text into what has the keyboard focus on the device (any \
characters).
                                -s/--secret: read the text from stdin instead (hidden while you \
type, sent when
                                you press Enter; a pipe works too), so it never appears in a \
command line or
                                in the shell history; -e/--enter: press Enter on the device \
afterwards
  input <sequence>              steps: down X Y | move X Y [ms] | up | wait ms | tap X Y [ms] | \
swipe X1 Y1 X2 Y2 [ms]
                                separated by `;`, e.g.  tdt input 'down 640 790; move 640 500 \
200; wait 400; up'
  input -f <file> | -           read the sequence from a file / stdin
  mirror [--layout L[:V]]       window with the device's screen; mouse and keyboard in the window \
control the device
  control [--layout L[:V]]      no window: this computer's mouse and keyboard control the device \
(needs the `input`
                                group); Ctrl+Alt+Esc hands them back to this computer and takes \
them again
                                --layout: what the keys type on the device (default: this \
computer's layout)
  reboot [recovery] [-w|--wait] restart the device (or boot into recovery); --wait: until tdt \
reaches it again
                                (Rooted debugging is off after a restart; debug builds ask on the \
device whether to keep it)
  shutdown                      switch the device off
  key                           print this computer's key fingerprint
  forget [host]                 forget the remembered device keys of host (after a factory reset \
or for another
                                device on the same address)
  help

host: -H or $TDT_HOST (default 172.16.42.1, the device over USB); port 5788 (root: 578).
The first connection from a new computer asks for permission on the device.";

# taunus-pinpad

The passcode window: set, change or remove the device passcode. `taunus-authd` starts it (as the
user `taunus-pin`, made at first boot) when Settings or the shell send `passcode open
on|change|off`; it is the only way the passcode changes, and authd is the only holder of it. The
window sends each code it gets to authd over a socket pair (`status`, `check`, `passcode OLD NEW`);
authd counts wrong codes and stores the result.

What is typed comes from the touchscreen and the keyboards/remotes, read straight from their input
devices, which authd opened and grabbed (EVIOCGRAB) as root and handed over: nobody else gets those
events, and the kernel drops events another client writes into a grabbed device. The compositor's
own input is switched off here (`taunus_wl::init_isolated`), so a program that fakes touch or keys
in the session cannot press anything. The window is still drawn by the compositor, like every other.

Only authd starts it:

    taunus-pinpad --kind on|change|off --link FD [--touch FD] [--keys FD,FD] [--feed FD]

Exit status 0: the passcode was changed; 1: it was not. `src/touch.rs` maps the controller's
coordinates with the device profile's calibration and rotation, `src/evdev.rs` reads the devices,
`src/typed.rs` brings what they give to the window, `src/flow.rs` is the sequence of steps. Not done
yet: moving the focus by arrow keys (a remote types digits and confirms), and the digits are visible
to the compositor (it draws the window), so this proves a person is there, not that the code stays
secret.

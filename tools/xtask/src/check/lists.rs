//! What a built image must, and must not, contain.

pub const PRESENT: &str = "
    /init /usr/local/sbin/taunus-firstboot /usr/local/sbin/taunus-datamount
    /usr/local/sbin/taunus-usb /usr/local/sbin/taunus-flash /usr/local/sbin/taunus-hwd
    /usr/local/sbin/resolvconf /usr/local/bin/poweroff /usr/local/bin/reboot
    /usr/local/bin/taunus-shell /usr/local/bin/taunus-settings /usr/local/bin/taunus-setup
    /usr/local/bin/taunus-chat /usr/local/bin/taunus-voice
    /usr/share/taunus/voice/hey_jarvis_v0.1.onnx /usr/local/share/applications/taunus-chat.desktop
    /usr/bin/llama-server /usr/local/bin/tdtd /etc/.firstboot /etc/taunus-build /etc/inittab
    /etc/fstab /usr/share/taunus/device.toml /etc/xdg/labwc/rc.xml /sbin/init /usr/bin/labwc
    /usr/bin/amixer /lib/apk/db/scripts.tar.gz /etc/wireplumber/wireplumber.conf.d/10-taunus.conf
    /usr/share/alsa/ucm2/ucm.conf /usr/local/share/taunus/os-release /etc/init.d/taunus-hwd
    /etc/init.d/tdtd-root /etc/init.d/taunus-keyd /usr/local/sbin/taunus-keyd
    /etc/init.d/taunus-authd /usr/local/sbin/taunus-authd /etc/init.d/taunus-splash
    /usr/local/sbin/taunus-splash /usr/local/bin/taunus-webview /usr/bin/pipewire
    /usr/bin/wireplumber /usr/lib/spa-0.2/bluez5/libspa-bluez5.so /etc/bluetooth/main.conf
    /usr/local/bin/taunus-castd /usr/local/bin/taunus-servicesd /usr/local/bin/taunus-skillsd
    /usr/share/taunus/skill-key.pub /usr/bin/shairport-sync /usr/local/sbin/taunus-updated
    /etc/init.d/taunus-updated /usr/lib/libtaunus_ui.so /usr/share/taunus/theme/slint/index.slint
    /usr/lib/ruby/site_ruby/taunus/ui.rb /usr/bin/ruby /usr/share/taunus/update-key.pub
    /usr/lib/taunus/spa-ldac/bluez5/libspa-codec-bluez5-ldac.so
    /usr/lib/taunus/spa-ldac/libldacBT_dec.so.1 /usr/local/bin/taunus-files
    /usr/local/bin/taunus-filechooser /usr/local/share/applications/taunus-files.desktop
    /usr/local/bin/ldropd /usr/local/bin/ldrop /etc/xdg/ldrop/config.toml /etc/machine-info
    /usr/local/sbin/taunus-linkd /usr/local/sbin/taunus-pinpad /etc/init.d/taunus-linkd
    /etc/dbus-1/system.d/taunus-link.conf /usr/local/bin/taunus-companiond";

pub const EXECUTABLE: &str = "
    /init /usr/local/sbin/taunus-firstboot /usr/local/sbin/taunus-datamount
    /usr/local/sbin/taunus-usb /usr/local/sbin/taunus-flash /usr/local/sbin/taunus-hwd
    /usr/local/sbin/resolvconf /usr/local/bin/poweroff /usr/local/bin/reboot";

/// the shell scripts the system services replaced, doas, Flatpak, macropad, the fixed audio nodes
pub const GONE: &str = "
    /usr/local/sbin/firstboot /usr/local/sbin/data-mount /usr/local/sbin/usb-gadget
    /usr/local/sbin/taunus-audio /usr/local/sbin/taunus-factory-reset /etc/init.d/taunus-audio
    /etc/pipewire/pipewire.conf.d/10-taunus-speaker.conf
    /etc/pipewire/pipewire.conf.d/11-taunus-mic.conf /etc/doas.d /usr/bin/doas /usr/bin/flatpak
    /usr/bin/bazaar /usr/local/share/taunus/flathub.flatpakrepo /opt/macropad
    /usr/local/bin/macropad /usr/local/share/applications/macropad.desktop";

/// the ways in of debug builds, and their tools (packages.txt @debug, debug-only apps)
pub const DEBUG_ONLY: &str = "
    /root/.ssh/authorized_keys /usr/sbin/sshd /etc/init.d/tdtd /bin/bbsuid
    /usr/local/bin/taunus-gallery /usr/local/share/applications/taunus-gallery.desktop
    /usr/libexec/libinput/libinput-debug-events /usr/bin/evtest /usr/bin/wayland-info
    /usr/bin/fastfetch /usr/bin/wlr-randr /usr/bin/firefox /usr/bin/spotifyd";

/// the programs that act on the build type carry it (taunus_core::build_type, tdtd)
pub const TYPED: &str = "
    /usr/local/sbin/taunus-authd /usr/local/bin/taunus-shell /usr/local/bin/taunus-settings
    /usr/local/bin/tdtd /usr/local/sbin/taunus-linkd";

/// The setuid/setgid files a release image may carry: first boot clears their bits
/// (taunus-firstboot, NO_SETUID), so a new one fails the check until it is justified or added to
/// both lists.
pub const SETUID: &str = "
    /usr/libexec/dbus-daemon-launch-helper /usr/sbin/unix_chkpwd /usr/bin/wall";

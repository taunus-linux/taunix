# what images of before the system services had: the shell scripts, the fixed audio nodes, doas,
# Flatpak, macropad. The session user leaves the input group (taunus-hwd reads the keys)
rm -f /usr/local/sbin/firstboot /usr/local/sbin/data-mount /usr/local/sbin/usb-gadget \
	/usr/local/sbin/taunus-audio /usr/local/sbin/taunus-factory-reset /etc/init.d/taunus-audio \
	/etc/pipewire/pipewire.conf.d/10-taunus-speaker.conf \
	/etc/pipewire/pipewire.conf.d/11-taunus-mic.conf /usr/local/share/taunus/flathub.flatpakrepo \
	/usr/local/share/applications/macropad.desktop /usr/local/bin/macropad
rm -rf /etc/doas.d /opt/macropad
rc-update -q del taunus-audio default 2>/dev/null
rc-update -q add taunus-hwd default
rc-service -q taunus-hwd start
delgroup pad input 2>/dev/null
true

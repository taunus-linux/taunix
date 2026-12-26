# an image of before the build types (or a debug one): its ways in go (ssh, the serial root login;
# su with busybox-suid below). The old root services keep running until the reboot.
rc-service -q sshd stop 2>/dev/null
rc-update -q del sshd default 2>/dev/null
rm -f /root/.ssh/authorized_keys
rm -rf /etc/ssh/sshd_config.d
if grep -q '^ttyGS0:.*--autologin root' /etc/inittab; then
	sed -i '/^ttyGS0:.*--autologin root/d' /etc/inittab
	kill -HUP 1
fi
# the debug-only Gallery app
rm -f /usr/local/bin/taunus-gallery /usr/local/share/applications/taunus-gallery.desktop \
	/usr/share/icons/hicolor/scalable/apps/taunus-gallery.svg
# alpine-base pulls in busybox-suid and openssh in world would stay: out of world, the release set
# below replaces them in one go (an `apk del alpine-base` alone could take apk-tools with it)
tr ' ' '\n' </etc/apk/world | grep . |
	grep -vxE 'alpine-base|openssh|openssh-server|openssh-sftp-server' >/etc/apk/world.new \
	&& mv /etc/apk/world.new /etc/apk/world
true

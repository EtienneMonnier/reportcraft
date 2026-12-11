#!/bin/sh
# deb/rpm post-install and post-remove: refresh the desktop, MIME and icon caches.
# Every tool is optional; missing ones are skipped.
#
# From storytold/gridcraft packaging/linux/postinst.sh at 03dafaa5efd2a06a7d987f394dcdf5b35adc4fe1
# (Copyright (c) 2026 ArtCraft Team and the GridCraft contributors, MIT OR Apache-2.0), unchanged
# apart from this comment.
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database /usr/share/mime || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0

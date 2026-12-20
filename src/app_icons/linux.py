import base64
import os
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gio, Gtk, GLib

theme = Gtk.IconTheme.get_default()
if theme is None:
    raise SystemExit(0)
for ext in os.environ["RUSTZONE_EXTENSIONS"].split():
    try:
        if ext == "link":
            app = Gio.AppInfo.get_default_for_uri_scheme("https")
        else:
            mime, uncertain = Gio.content_type_guess("resource." + ext, None)
            if uncertain:
                continue
            app = Gio.AppInfo.get_default_for_type(mime, False)
        if app and app.get_icon():
            info = theme.lookup_by_gicon(app.get_icon(), 96, Gtk.IconLookupFlags.FORCE_SIZE)
            if info:
                _, data = info.load_icon().save_to_bufferv("png", [], [])
                print(ext, base64.b64encode(data).decode("ascii"))
    except GLib.Error:
        continue

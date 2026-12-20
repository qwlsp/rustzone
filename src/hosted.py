"""A single, ephemeral RustZone tool window. Never submit on behalf of the user."""
import json
import sys
from urllib.parse import urlsplit

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
gi.require_version("Soup", "3.0")
from gi.repository import GLib, Gtk, WebKit2, Soup

GLib.set_prgname("rustzone")
url, title, target, session, origin = json.load(sys.stdin)
window = Gtk.Window(title="RustZone")
window.set_icon_name("rustzone")
window.set_default_size(1060, 760)
window.connect("destroy", Gtk.main_quit)
bar = Gtk.HeaderBar(title=title, show_close_button=True)
window.set_titlebar(bar)
context = WebKit2.WebContext.new_ephemeral()
view = WebKit2.WebView.new_with_context(context)
window.add(view)
view.get_settings().set_enable_fullscreen(True)
view.connect("enter-fullscreen", lambda *_: window.fullscreen())
view.connect("leave-fullscreen", lambda *_: window.unfullscreen())
for glyph, action in [("go-previous", view.go_back), ("view-refresh", view.reload)]:
    button = Gtk.Button.new_from_icon_name(glyph, Gtk.IconSize.BUTTON)
    button.connect("clicked", lambda _, fn=action: fn())
    bar.pack_start(button)


def location(*_):
    current = view.get_uri() or url
    bar.set_subtitle(urlsplit(current).hostname or "")


def locate(widget, event):
    if event != WebKit2.LoadEvent.FINISHED or not target:
        return
    if widget.get_uri() != url:
        return
    # Search within rendered course content, including open shadow trees.
    # Leave all choices and actions to the user, even for unique matches.
    script = """
    (() => {
      if (location.origin !== %s) return;
      const query = %s, normalize = s => s.replace(/\\s+/g, ' ').trim();
      let count = 0;
      const timer = setInterval(() => {
        if (++count >= 16) clearInterval(timer);
        const roots = [document];
        for (const root of roots) {
          for (const el of root.querySelectorAll('*')) {
            if (el.shadowRoot) roots.push(el.shadowRoot);
            if (el.matches("html, body, script, style") || !el.getClientRects().length) continue;
            const hit = /^qi=\\d+$/.test(query)
              ? el.localName === 'a' && new URL(el.href, location.href).searchParams.get('qi') === query.slice(3)
              : normalize(query) && normalize(el.textContent).includes(normalize(query)) &&
                !Array.from(el.children).some(child => normalize(child.textContent).includes(normalize(query)));
            if (hit) {
              clearInterval(timer);
              el.scrollIntoView({block:'center'});
              el.style.outline = '2px solid #daac24';
              return;
            }
          }
        }
      }, 500);
    })()
    """ % (json.dumps(origin), json.dumps(target))
    widget.evaluate_javascript(script, -1, None, None, None, None, None)


view.connect("notify::uri", location)
view.connect("load-changed", locate)
window.show_all()
cookies = context.get_cookie_manager()
pending = []
if session and url.startswith(origin + "/d2l/"):
    host = GLib.Uri.parse(origin, GLib.UriFlags.NONE)
    for pair in session.split(";"):
        if "=" in pair and "\n" not in pair and "\r" not in pair:
            cookie = Soup.Cookie.parse(pair.strip() + "; Path=/; Secure; HttpOnly", host)
            if cookie and cookie.get_domain() == host.get_host():
                pending.append(cookie)


def start(manager=None, result=None, *_):
    if manager:
        try:
            manager.add_cookie_finish(result)
        except GLib.Error:
            pass
    if pending:
        cookies.add_cookie(pending.pop(), None, start, None)
    else:
        view.load_uri(url)


start()
Gtk.main()

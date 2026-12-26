"""A GTK 4 window that uses the token it was launched with some 30 ms after its first picture.

Ours, for tests/real_programs.rs: none of the machine's programs does it that late.
"""

import os

TOKEN = os.environ.pop("XDG_ACTIVATION_TOKEN", None)  # before GTK reads it, and uses it at once

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk


def on_activate(app):
    window = Gtk.ApplicationWindow(application=app, default_width=400, default_height=300)
    ticks = 0

    def use_token():
        window.set_startup_id(TOKEN)
        window.present()
        return GLib.SOURCE_REMOVE

    def tick(*_):
        # a second frame only comes once the first is on the screen
        nonlocal ticks
        ticks += 1
        if ticks < 2:
            return GLib.SOURCE_CONTINUE
        GLib.timeout_add(20, use_token)  # Koema Comp waits 100 ms for it
        return GLib.SOURCE_REMOVE

    if TOKEN:
        window.add_tick_callback(tick)
    window.present()


app = Gtk.Application(application_id="org.koema.LateToken")
app.connect("activate", on_activate)
app.run()

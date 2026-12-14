import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib
app = Gtk.Application(application_id="org.example.AnnounceRepro")
def activate(app):
    win = Gtk.ApplicationWindow(application=app)
    win.present()
    def go():
        print("announcing", flush=True)
        win.announce("hello", Gtk.AccessibleAnnouncementPriority.MEDIUM)
        print("survived", flush=True)
        app.quit()
        return False
    GLib.timeout_add(500, go)
app.connect("activate", activate)
app.run([])

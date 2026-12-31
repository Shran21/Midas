"""The Linux companion against a stand-in for the desktop's portal, with a real picture from PipeWire.

Run inside `dbus-run-session`, with the system's own Python, which has GObject introspection.
"""

import json
import os
import pathlib
import subprocess
import tempfile
import threading
import time

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

BUS, OBJECT = "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop"
NOTIFY = {"PointerMotionAbsolute": "udd", "PointerButton": "iu", "PointerAxisDiscrete": "ui", "KeyboardKeycode": "iu",
          "KeyboardKeysym": "iu"}


def method(name, takes, gives="o"):
    inner = "".join(f'<arg type="{one}" direction="in"/>' for one in takes)
    return f'<method name="{name}">{inner}<arg type="{gives}" direction="out"/></method>'


def notified(name, takes):
    inner = "".join(f'<arg type="{one}" direction="in"/>' for one in ["o", "a{sv}", *takes])
    return f'<method name="Notify{name}">{inner}</method>'


DESKTOP = f"""<node>
<interface name="org.freedesktop.portal.RemoteDesktop">
{method("CreateSession", ["a{sv}"])}{method("SelectDevices", ["o", "a{sv}"])}{method("Start", ["o", "s", "a{sv}"])}
{"".join(notified(name, takes) for name, takes in NOTIFY.items())}
</interface>
<interface name="org.freedesktop.portal.ScreenCast">
{method("SelectSources", ["o", "a{sv}"])}{method("OpenPipeWireRemote", ["o", "a{sv}"], "h")}
</interface></node>"""
SESSION = """<node><interface name="org.freedesktop.portal.Session"><method name="Close"/>
<signal name="Closed"><arg type="a{sv}"/></signal></interface></node>"""


class Portal:
    """Says yes, or no to `Start`; writes down everything it is told to type."""

    def __init__(self, node, refuses):
        self.node, self.refuses, self.heard, self.asked, self.closed = node, refuses, [], {}, False
        self.loop = GLib.MainLoop(context=GLib.MainContext())
        ready = threading.Event()
        threading.Thread(target=self.run, args=(ready,), daemon=True).start()
        assert ready.wait(10), "the portal did not start"

    def run(self, ready):
        self.loop.get_context().push_thread_default()
        address = Gio.dbus_address_get_for_bus_sync(Gio.BusType.SESSION, None)
        flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
        self.bus = Gio.DBusConnection.new_for_address_sync(address, flags, None, None)
        for interface in Gio.DBusNodeInfo.new_for_xml(DESKTOP).interfaces:
            self.bus.register_object(OBJECT, interface, self.call, None, None)
        self.bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
                           GLib.Variant("(su)", (BUS, 4)), None, Gio.DBusCallFlags.NONE, -1, None)
        ready.set()
        self.loop.run()

    def stop(self):
        self.loop.get_context().invoke_full(GLib.PRIORITY_DEFAULT, self.loop.quit)
        self.bus.close_sync(None)

    def session(self, bus, sender, path, interface, name, parameters, invocation):
        self.closed = True
        invocation.return_value(None)

    def call(self, bus, sender, path, interface, name, parameters, invocation):
        values = parameters.unpack()
        if name.startswith("Notify"):
            self.heard.append((name.removeprefix("Notify"), *values[2:]))
            invocation.return_value(None)
            if self.heard[-1] == ("KeyboardKeysym", 0x01000151, 0):
                # The user presses the desktop's own button that ends the sharing.
                bus.emit_signal(sender, self.path, "org.freedesktop.portal.Session", "Closed",
                                GLib.Variant("(a{sv})", ({},)))
            return
        if name == "OpenPipeWireRemote":
            import socket
            remote = socket.socket(socket.AF_UNIX)
            remote.connect(os.environ["XDG_RUNTIME_DIR"] + "/pipewire-0")
            fds = Gio.UnixFDList.new()
            fds.append(remote.fileno())
            remote.close()
            invocation.return_value_with_unix_fd_list(GLib.Variant("(h)", (0,)), fds)
            return
        options, answer, code = values[-1], {}, 0
        self.asked[name] = options
        if name == "CreateSession":
            self.path = f"{OBJECT}/session/trial/{options['session_handle_token']}"
            bus.register_object(self.path, Gio.DBusNodeInfo.new_for_xml(SESSION).interfaces[0], self.session, None, None)
            answer = {"session_handle": GLib.Variant("s", self.path)}
        elif name == "Start" and self.refuses:
            code = 1
        elif name == "Start":
            about = {"position": GLib.Variant("(ii)", (0, 0)), "size": GLib.Variant("(ii)", (640, 360))}
            answer = {"devices": GLib.Variant("u", 3), "streams": GLib.Variant("a(ua{sv})", [(self.node, about)])}
        request = f"{OBJECT}/request/{sender[1:].replace('.', '_')}/{options['handle_token']}"
        invocation.return_value(GLib.Variant("(o)", (request,)))
        bus.emit_signal(sender, request, "org.freedesktop.portal.Request", "Response",
                        GLib.Variant("(ua{sv})", (code, answer)))


def trial(name):
    subprocess.run(["cargo", "test", "-q", "--locked", "-p", "midas-agent-linux-desktop", "--", "--ignored", "--exact",
                    f"portal::tests::{name}"], check=True, timeout=600)


with tempfile.TemporaryDirectory(prefix="midas-portal-") as folder:
    os.environ["XDG_RUNTIME_DIR"] = folder
    programs = [subprocess.Popen(["pipewire"])]
    try:
        for _ in range(50):
            if pathlib.Path(folder, "pipewire-0").exists():
                break
            time.sleep(0.2)
        programs.append(subprocess.Popen(["wireplumber"]))
        time.sleep(2)
        programs.append(subprocess.Popen([
            "gst-launch-1.0", "-q", "videotestsrc", "is-live=true", "pattern=solid-color", "foreground-color=0xff206040",
            "!", "video/x-raw,format=BGRx,width=640,height=360,framerate=15/1",
            "!", "pipewiresink", "mode=provide", "stream-properties=p,media.class=Video/Source,node.name=midas-trial"]))
        node = None
        for _ in range(50):
            for one in json.loads(subprocess.check_output(["pw-dump"], text=True) or "[]"):
                properties = (one.get("info") or {}).get("props") or {}
                if one["type"].endswith("Node") and properties.get("node.name") == "midas-trial":
                    node = one["id"]
            if node:
                break
            time.sleep(0.2)
        assert node, "PipeWire has no picture"

        portal = Portal(node, refuses=False)
        trial("a_shared_screen_is_seen_and_typed_into_until_the_user_ends_it")
        assert portal.asked["SelectDevices"]["types"] == 3 and portal.asked["SelectSources"]["cursor_mode"] == 2
        assert not any("persist" in key or "restore" in key for one in portal.asked.values() for key in one), portal.asked
        assert portal.heard == [
            ("PointerMotionAbsolute", node, 10.0, 20.0),
            ("PointerButton", 0x110, 1), ("PointerButton", 0x110, 0),
            ("PointerAxisDiscrete", 0, 1),
            ("KeyboardKeycode", 30, 1), ("KeyboardKeycode", 30, 0),
            ("KeyboardKeysym", 0x01000151, 1), ("KeyboardKeysym", 0x01000151, 0),
        ], portal.heard
        assert portal.closed, "the session stayed open"
        portal.stop()

        portal = Portal(node, refuses=True)
        trial("a_refusal_in_the_desktops_window_is_one")
        assert portal.closed and not portal.heard
        portal.stop()
    finally:
        for program in reversed(programs):
            program.terminate()
            program.wait()
print("a shared Wayland screen is seen and typed into, and a refusal or the user's end is respected")

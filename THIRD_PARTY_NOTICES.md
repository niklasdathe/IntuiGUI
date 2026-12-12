# Third-party notices

IntuiGUI is proprietary, all rights reserved (see [`LICENSE`](LICENSE)), except the
files below. They are LinuxCNC QtVCP code, or are built on it, and LinuxCNC is
licensed under the GNU General Public License. They stay under the GPL, and the
proprietary licence does not apply to them.

| Files | Origin | Licence |
| --- | --- | --- |
| `plugins/qtvcp_plugin.py` | Copy of LinuxCNC `lib/python/qtvcp/plugins/qtvcp_plugin.py` (Chris Morley, 2012), one line changed | GPL-2.0-or-later (header in the file) |
| `plugins/simplewidgets_plugin.py` | Copy of LinuxCNC `lib/python/qtvcp/plugins/simplewidgets_plugin.py` with a `TouchFileManager` plugin added | GPL-2.0-or-later (LinuxCNC) |
| `widgets/touch_gcode_graphics.py` | Built on QtVCP's `Lcnc_3dGraphics` / `gcode_graphics` widget | GPL-3.0 ([`LICENSE-GPL-3.0`](LICENSE-GPL-3.0)) |
| `widgets/touch_file_manager.py` | QtVCP widget (subclasses and imports QtVCP core) | GPL-3.0 ([`LICENSE-GPL-3.0`](LICENSE-GPL-3.0)) |
| `IntuiGUI/IntuiGUI_handler.py` | QtVCP screen handler (QtVCP handler structure, imports QtVCP and Vismach) | GPL-3.0 ([`LICENSE-GPL-3.0`](LICENSE-GPL-3.0)) |

The full GPL version 3 text is in [`LICENSE-GPL-3.0`](LICENSE-GPL-3.0). GPL-2.0-or-later
files may be used under version 3.

Everything else in the repository (the Qt Designer `.ui` layout, the `.qss` style, the
icons, the `IntuiGUI_Config/` machine configuration and scripts, `update_intuigui.sh`,
the documentation, and any new code such as the Rust rewrite) is covered by the
proprietary `LICENSE`.

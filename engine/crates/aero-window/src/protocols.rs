//! Written by scripts/wlgen.py from the descriptions of Wayland's protocols. Don't edit.

/// Name, what goes in as in C's `wl_message`, and the interface of each argument.
pub type Message = (&'static str, &'static str, &'static str);

pub struct Protocol {
    pub name: &'static str,
    pub version: i32,
    pub requests: &'static [Message],
    pub events: &'static [Message],
}

pub const ALL: &[Protocol] = &[
    Protocol {
        name: "xdg_wm_base",
        version: 7,
        requests: &[
            ("destroy", "", ""),
            ("create_positioner", "n", "xdg_positioner"),
            ("get_xdg_surface", "no", "xdg_surface,wl_surface"),
            ("pong", "u", ""),
        ],
        events: &[
            ("ping", "u", ""),
        ],
    },
    Protocol {
        name: "xdg_surface",
        version: 7,
        requests: &[
            ("destroy", "", ""),
            ("get_toplevel", "n", "xdg_toplevel"),
            ("get_popup", "n?oo", "xdg_popup,xdg_surface,xdg_positioner"),
            ("set_window_geometry", "iiii", ",,,"),
            ("ack_configure", "u", ""),
        ],
        events: &[
            ("configure", "u", ""),
        ],
    },
    Protocol {
        name: "xdg_toplevel",
        version: 7,
        requests: &[
            ("destroy", "", ""),
            ("set_parent", "?o", "xdg_toplevel"),
            ("set_title", "s", ""),
            ("set_app_id", "s", ""),
            ("show_window_menu", "ouii", "wl_seat,,,"),
            ("move", "ou", "wl_seat,"),
            ("resize", "ouu", "wl_seat,,"),
            ("set_max_size", "ii", ","),
            ("set_min_size", "ii", ","),
            ("set_maximized", "", ""),
            ("unset_maximized", "", ""),
            ("set_fullscreen", "?o", "wl_output"),
            ("unset_fullscreen", "", ""),
            ("set_minimized", "", ""),
        ],
        events: &[
            ("configure", "iia", ",,"),
            ("close", "", ""),
            ("configure_bounds", "4ii", ","),
            ("wm_capabilities", "5a", ""),
        ],
    },
    Protocol {
        name: "zxdg_decoration_manager_v1",
        version: 2,
        requests: &[
            ("destroy", "", ""),
            ("get_toplevel_decoration", "no", "zxdg_toplevel_decoration_v1,xdg_toplevel"),
        ],
        events: &[],
    },
    Protocol {
        name: "zxdg_toplevel_decoration_v1",
        version: 2,
        requests: &[
            ("destroy", "", ""),
            ("set_mode", "u", ""),
            ("unset_mode", "", ""),
        ],
        events: &[
            ("configure", "u", ""),
        ],
    },
    Protocol {
        name: "zwp_relative_pointer_manager_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("get_relative_pointer", "no", "zwp_relative_pointer_v1,wl_pointer"),
        ],
        events: &[],
    },
    Protocol {
        name: "zwp_relative_pointer_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
        ],
        events: &[
            ("relative_motion", "uuffff", ",,,,,"),
        ],
    },
    Protocol {
        name: "zwp_pointer_constraints_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("lock_pointer", "noo?ou", "zwp_locked_pointer_v1,wl_surface,wl_pointer,wl_region,"),
            ("confine_pointer", "noo?ou", "zwp_confined_pointer_v1,wl_surface,wl_pointer,wl_region,"),
        ],
        events: &[],
    },
    Protocol {
        name: "zwp_locked_pointer_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("set_cursor_position_hint", "ff", ","),
            ("set_region", "?o", "wl_region"),
        ],
        events: &[
            ("locked", "", ""),
            ("unlocked", "", ""),
        ],
    },
    Protocol {
        name: "wp_fractional_scale_manager_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("get_fractional_scale", "no", "wp_fractional_scale_v1,wl_surface"),
        ],
        events: &[],
    },
    Protocol {
        name: "wp_fractional_scale_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
        ],
        events: &[
            ("preferred_scale", "u", ""),
        ],
    },
    Protocol {
        name: "wp_viewporter",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("get_viewport", "no", "wp_viewport,wl_surface"),
        ],
        events: &[],
    },
    Protocol {
        name: "wp_viewport",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("set_source", "ffff", ",,,"),
            ("set_destination", "ii", ","),
        ],
        events: &[],
    },
    Protocol {
        name: "wp_cursor_shape_manager_v1",
        version: 2,
        requests: &[
            ("destroy", "", ""),
            ("get_pointer", "no", "wp_cursor_shape_device_v1,wl_pointer"),
            ("get_tablet_tool_v2", "no", "wp_cursor_shape_device_v1,zwp_tablet_tool_v2"),
        ],
        events: &[],
    },
    Protocol {
        name: "wp_cursor_shape_device_v1",
        version: 2,
        requests: &[
            ("destroy", "", ""),
            ("set_shape", "uu", ","),
        ],
        events: &[],
    },
    Protocol {
        name: "wp_single_pixel_buffer_manager_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("create_u32_rgba_buffer", "nuuuu", "wl_buffer,,,,"),
        ],
        events: &[],
    },
    Protocol {
        name: "zwp_idle_inhibit_manager_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
            ("create_inhibitor", "no", "zwp_idle_inhibitor_v1,wl_surface"),
        ],
        events: &[],
    },
    Protocol {
        name: "zwp_idle_inhibitor_v1",
        version: 1,
        requests: &[
            ("destroy", "", ""),
        ],
        events: &[],
    },
];

//! Application configuration, one file per framework config. A loader only
//! runs when a module or command first asks for its config. Each entry is
//! `module::loader`; `nakara add` and `nakara remove` edit the lines above the
//! `nakara:configs:end` marker.

nakara::core::configs![
    app::app,
    logging::logging,
    // nakara:configs:end
];

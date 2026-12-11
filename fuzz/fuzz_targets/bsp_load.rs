// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 3d: `csrs_bsp::load` on any bytes, as a world and as another brush model. It must return, never
//! panic, and a map it accepts must keep its id promise (`Bsp::check_ids`). The first byte picks the mode.
#![no_main]
use csrs_bsp::testkit::CS_HULLS;
use csrs_bsp::LoadOptions;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&mode, file)) = data.split_first() else { return };
    let patch = b"{ \"classname\" \"worldspawn\" } { \"model\" \"*1\" \"origin\" \"1 2 3\" }";
    let opts = LoadOptions { world: mode & 1 == 0, hulls: CS_HULLS, entities: (mode & 2 != 0).then_some(patch.as_slice()) };
    if let Ok(b) = csrs_bsp::load(file, &opts) {
        if let Err(e) = b.check_ids() {
            panic!("accepted a map that breaks the id promise: {e}");
        }
        assert_eq!(b.models.len(), b.submodels.len());
    }
});

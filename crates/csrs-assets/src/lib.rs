// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage A0 tooling: build the content-addressed asset manifest that lets the
//! CSJS browser client download only the files a map needs.

pub mod manifest;
pub mod paths;
pub mod scan;

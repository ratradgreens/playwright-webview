//! Checks for the release-build gate. trybuild compiles with debug assertions on, so the gate is
//! tested by running cargo directly in release mode; see tests/release_gate.rs.

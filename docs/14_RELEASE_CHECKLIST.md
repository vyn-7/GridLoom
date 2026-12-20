# Build, Packaging, and Release Checklist

## 1. Before a release candidate

### Product correctness
- [ ] P0 acceptance criteria pass.
- [ ] All findings have tested rule IDs and documented limitations.
- [ ] Unsupported files/features are shown in the report.
- [ ] No source workbook is written or modified.
- [ ] No macro or formula execution path exists.

### Security and privacy
- [ ] Security checklist in `docs/04_SECURITY_AND_PRIVACY.md` passes.
- [ ] Tauri capability permissions are minimal and reviewed.
- [ ] CSP is restrictive for the bundled app.
- [ ] No runtime network requests occur during scanning.
- [ ] Default exports exclude raw formulas/VBA and absolute paths unless explicitly chosen.
- [ ] CSV injection tests pass (HTML export removed 2026-12-20; see D-008).
- [ ] Deletion of app-stored project data works as documented.

### Quality
- [ ] Formatting/lint/type-check/build/test commands run successfully.
- [ ] Tests include malformed and resource-limit fixtures.
- [ ] No known parser panic or unbounded allocation path is open.
- [ ] Scan cancellation and partial results are accurate.
- [ ] Performance measurements include machine/build details and are not presented as universal guarantees.

### Documentation
- [ ] README installation/build/use instructions match actual commands.
- [ ] Current OS support claims match tested platforms.
- [ ] Data directory and deletion behavior are documented.
- [ ] Report scope and limitations are documented.
- [ ] AI assistance disclosure is accurate for CS50x.
- [ ] Release notes list known limitations.

## 2. Linux development build

- [ ] Verify installed Rust/Cargo/Node/package-manager versions.
- [ ] Install only the documented Tauri system prerequisites.
- [ ] Build from a clean checkout.
- [ ] Run in the actual desktop environment, not only a browser dev server.
- [ ] Test file dialog, SQLite location/permissions, scan, export, cancellation, restart, and deletion.
- [ ] Test both light/dark themes if both are shipped.

## 3. Windows validation

- [ ] Build on a supported Windows toolchain or CI runner.
- [ ] Install on a clean test system where practical.
- [ ] Verify WebView/runtime assumptions and file dialogs.
- [ ] Verify output paths, long/unicode paths, read-only source handling, and database location.
- [ ] Confirm there are no hidden downloads/network calls during scan.
- [ ] Record whether installer signing is present; do not imply a signature if none exists.
- [ ] Test a synthetic `.xlsm` workbook without executing macros.

## 4. Public demo and distribution

- [ ] Only synthetic fixtures are included.
- [ ] No local database or private path is accidentally packaged.
- [ ] Report exports do not disclose personal or proprietary details.
- [ ] The app has a version number and a clear about/help panel.
- [ ] Any update mechanism is omitted until it has a security design and explicit user-visible policy.
- [ ] User-facing disclaimer does not overstate safety or coverage.

## 5. Release notes structure

Include version, supported OS/builds, major capabilities, improvements, tested formats, known limitations, security/privacy changes, migration notes, and any known issue affecting report interpretation.

# PenDevo icon pack

Icon: 03 Curly braces, pencil tip down. Two sources in `svg/`:
- `pendevo-icon.svg`: sketch version (wobble filter + colored-pencil hatching), used for 128 px and up.
- `pendevo-icon-small.svg`: simplified version (solid fills, thicker lines, no wobble), used for 96 px and below.

## Windows app (Rust)
- `windows/pendevo.ico` holds 16, 20, 24, 32, 40, 48, 64 and 256 px. Embed it in `pendevo.exe` with the `winres` (or `embed-resource`) crate in `build.rs`:
  ```rust
  let mut res = winres::WindowsResource::new();
  res.set_icon("assets/icons/pendevo.ico");
  res.compile().unwrap();
  ```
- Window icon in eframe: load `png/pendevo-256.png` into `egui::IconData` and pass it to `ViewportBuilder::with_icon`.

## Web
Copy the files in `web/` to the site root and add to `<head>`:
```html
<link rel="icon" href="/favicon.ico" sizes="any">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<link rel="manifest" href="/site.webmanifest">
```

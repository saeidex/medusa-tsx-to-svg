# Medusa TSX → SVG

A small Rust CLI that extracts the `<svg>...</svg>` markup from Medusa React icon components and writes standalone `.svg` files. It uses no Node.js, Bun, React runtime, or Figma API.

## Run from the Medusa repository root

```powershell
cargo run --manifest-path .\tools\medusa-tsx-to-svg\Cargo.toml -- .\packages\design-system\icons\src\components .\crates\medusa-icons\assets\icons
```

Adjust the input/output paths to match your checkout. For example, the source folder may be `packages/design-system/icons/src/components`.

The output preserves relative subdirectories and changes each `.tsx` extension to `.svg`.

## Supported transformations

- Extracts the first root `<svg>...</svg>` element from each TSX file.
- Converts common JSX SVG attributes such as `strokeWidth`, `strokeLinecap`, `fillRule`, and `className` to SVG attribute names.
- Converts simple `color={color}` / `stroke={color}` / `fill={color}` expressions to `currentColor`.
- Converts boolean JSX attribute expressions (`true` / `false`) to XML strings.
- Removes React prop spreads, JSX comments, and common React-only attributes.
- Skips files containing expressions it cannot safely convert rather than silently producing broken SVG.

This is intentionally conservative: if a component uses conditional JSX, computed attributes, or embedded React logic, it is reported as skipped for manual handling.

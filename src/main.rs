use std::{env, fs, path::{Path, PathBuf}, process};

use anyhow::{Context, Result, bail};
use regex::{Captures, Regex};
use walkdir::WalkDir;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let input = args.next().map(PathBuf::from)
        .context("usage: medusa-tsx-to-svg <tsx-directory> <svg-output-directory>")?;
    let output = args.next().map(PathBuf::from)
        .context("usage: medusa-tsx-to-svg <tsx-directory> <svg-output-directory>")?;

    if args.next().is_some() {
        bail!("too many arguments; usage: medusa-tsx-to-svg <tsx-directory> <svg-output-directory>");
    }
    if !input.is_dir() {
        bail!("input directory does not exist: {}", input.display());
    }

    fs::create_dir_all(&output)
        .with_context(|| format!("could not create output directory {}", output.display()))?;

    let mut converted = 0usize;
    let mut skipped = 0usize;
    let mut ignored = 0usize;

    for entry in WalkDir::new(&input).follow_links(false) {
        let entry = entry?;
        if !entry.file_type().is_file()
            || !entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("tsx"))
        {
            continue;
        }

        let relative = entry.path().strip_prefix(&input)?;
        if is_test_file(relative) {
            ignored += 1;
            continue;
        }

        let destination = output.join(relative).with_extension("svg");
        let source = fs::read_to_string(entry.path())
            .with_context(|| format!("could not read {}", entry.path().display()))?;

        match convert_component(&source) {
            Ok(svg) => {
                if let Some(parent) = destination.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&destination, svg)
                    .with_context(|| format!("could not write {}", destination.display()))?;
                println!("converted {} -> {}", entry.path().display(), destination.display());
                converted += 1;
            }
            Err(error) => {
                eprintln!("skipped {}: {error}", entry.path().display());
                skipped += 1;
            }
        }
    }

    println!("\nFinished: {converted} converted, {skipped} skipped, {ignored} test files ignored.");
    Ok(())
}

fn is_test_file(path: &Path) -> bool {
    path.components().any(|component| component.as_os_str() == "__tests__")
        || path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
            name.ends_with(".spec.tsx") || name.ends_with(".test.tsx")
        })
}

fn convert_component(source: &str) -> Result<String> {
    let (start, open_end, close_start, end) = find_svg_element(source)
        .context("no complete <svg>...</svg> element found")?;

    let attrs = &source[start + 4..open_end];
    let body = &source[open_end + 1..close_start];
    let mut svg = format!("<svg{attrs}>{body}</svg>");

    // Remove JSX comments, React spreads, and ref forwarding.
    for pattern in [
        r"(?s)\{\s*/\*.*?\*/\s*\}",
        r"\s*\{\s*\.\.\.[^}]*\}",
        r"\s+ref\s*=\s*\{[^{}]*\}",
        r#"\s+(?:key|suppressHydrationWarning|suppressContentEditableWarning)="[^"]*""#,
    ] {
        svg = Regex::new(pattern)?.replace_all(&svg, "").into_owned();
    }

    // Convert JSX style objects into static SVG style attributes.
    // Example: style={{ mixBlendMode: "plus-lighter" }} -> style="mix-blend-mode:plus-lighter"
    let style_object = Regex::new(r"(?s)\bstyle\s*=\s*\{\s*\{([^{}]*)\}\s*\}")?;
    svg = style_object
        .replace_all(&svg, |captures: &Captures<'_>| {
            match convert_style_object(&captures[1]) {
                Some(style) => format!(r#"style="{style}""#),
                None => captures[0].to_owned(),
            }
        })
        .into_owned();

    // Resolve JSX expression attributes used by Medusa's generated icon components.
    let expression_attribute = Regex::new(r#"([A-Za-z_:][A-Za-z0-9_:.-]*)\s*=\s*\{([^{}]*)\}"#)?;
    svg = expression_attribute.replace_all(&svg, |captures: &Captures<'_>| {
        let attribute = &captures[1];
        let expression = captures[2].trim();
        let value = if expression == "color" || expression == "props.color" {
            "currentColor".to_owned()
        } else if expression.parse::<f64>().is_ok() {
            expression.to_owned()
        } else if expression == "true" || expression == "false" {
            expression.to_owned()
        } else {
            return captures[0].to_owned();
        };
        format!(r#"{attribute}="{value}""#)
    }).into_owned();

    // JSX camelCase SVG attributes -> SVG/XML attribute names.
    for (jsx, svg_name) in [
        ("className", "class"),
        ("strokeWidth", "stroke-width"),
        ("strokeLinecap", "stroke-linecap"),
        ("strokeLinejoin", "stroke-linejoin"),
        ("strokeMiterlimit", "stroke-miterlimit"),
        ("fillRule", "fill-rule"),
        ("clipRule", "clip-rule"),
        ("fillOpacity", "fill-opacity"),
        ("strokeOpacity", "stroke-opacity"),
        ("stopColor", "stop-color"),
        ("stopOpacity", "stop-opacity"),
        ("shapeRendering", "shape-rendering"),
        ("vectorEffect", "vector-effect"),
        ("colorInterpolation", "color-interpolation"),
        ("colorInterpolationFilters", "color-interpolation-filters"),
    ] {
        let attribute = Regex::new(&format!(r"\b{jsx}\s*="))?;
        svg = attribute.replace_all(&svg, format!("{svg_name}=")).into_owned();
    }

    // Drop event handlers if present. They are not valid static SVG behavior.
    svg = Regex::new(r#"\s+on[A-Z][A-Za-z0-9_-]*="[^"]*""#)?
        .replace_all(&svg, "").into_owned();

    if svg.contains("={") || svg.contains("{") || svg.contains("}") {
        bail!("contains a JSX expression this converter cannot safely resolve");
    }

    if !svg.starts_with("<svg") {
        bail!("failed to produce an SVG root element");
    }

    if !svg.contains("xmlns=") {
        svg = svg.replacen("<svg", r#"<svg xmlns="http://www.w3.org/2000/svg""#, 1);
    }

    let _ = end;
    Ok(format!("{svg}\n"))
}

fn convert_style_object(source: &str) -> Option<String> {
    let mut declarations = Vec::new();

    for declaration in source.split(',') {
        let declaration = declaration.trim();
        if declaration.is_empty() {
            continue;
        }

        let (property, raw_value) = declaration.split_once(':')?;
        let property = property.trim();
        let raw_value = raw_value.trim();
        if property.is_empty() || raw_value.is_empty() {
            return None;
        }

        let value = if (raw_value.starts_with('"') && raw_value.ends_with('"'))
            || (raw_value.starts_with('\'') && raw_value.ends_with('\''))
        {
            &raw_value[1..raw_value.len() - 1]
        } else if raw_value.parse::<f64>().is_ok() {
            raw_value
        } else {
            return None;
        };

        let mut css_property = String::new();
        for character in property.chars() {
            if character.is_ascii_uppercase() {
                css_property.push('-');
                css_property.push(character.to_ascii_lowercase());
            } else {
                css_property.push(character);
            }
        }

        declarations.push(format!("{css_property}:{value}"));
    }

    if declarations.is_empty() {
        None
    } else {
        Some(declarations.join(";"))
    }
}

fn find_svg_element(source: &str) -> Option<(usize, usize, usize, usize)> {
    let start = source.find("<svg")?;
    let after_name = start + 4;
    let next = source.as_bytes().get(after_name).copied()?;
    if !(next.is_ascii_whitespace() || next == b'>') {
        return None;
    }

    let open_end = source[after_name..].find('>')? + after_name;
    let close_start = source[open_end + 1..].find("</svg>")? + open_end + 1;
    let end = close_start + "</svg>".len();
    Some((start, open_end, close_start, end))
}

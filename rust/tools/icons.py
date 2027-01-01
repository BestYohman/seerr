# Writes src/icons.rs from the heroicons package Seerr uses: every icon, as SVG.
import os, re, sys
root = sys.argv[1]  # node_modules/@heroicons/react
out = ["//! Heroicons, the icons Seerr uses, written out by tools/icons.py.", "// Do not change by hand.", ""]
attr_re = re.compile(r'(\w+|"[\w-]+"):\s*("[^"]*"|[\d.]+)')
def to_attr(k):
    k = k.strip('"')
    return {'strokeLinecap': 'stroke-linecap', 'strokeLinejoin': 'stroke-linejoin', 'fillRule': 'fill-rule', 'clipRule': 'clip-rule', 'strokeWidth': 'stroke-width'}.get(k, k)
for size, style, module in [('24', 'outline', 'outline'), ('24', 'solid', 'solid'), ('20', 'solid', 'mini')]:
    folder = os.path.join(root, size, style)
    out.append(f"pub mod {module} {{")
    for name in sorted(os.listdir(folder)):
        if not name.endswith('Icon.js'):
            continue
        src = open(os.path.join(folder, name)).read()
        paths = []
        for m in re.finditer(r'createElement\("(path|circle|rect)", \{(.*?)\}\)', src, re.S):
            attrs = ' '.join(f'{to_attr(k)}="{v.strip(chr(34))}"' for k, v in attr_re.findall(m.group(2)))
            paths.append(f'<{m.group(1)} {attrs}/>')
        const = re.sub(r'(?<!^)(?=[A-Z])', '_', name[:-7]).upper()
        body = ''.join(paths).replace('\\', '\\\\')
        out.append(f'    pub const {const}: &str = r#"{body}"#;')
    out.append("}")
    out.append("")
out.append('''use maud::{Markup, PreEscaped};

/// An outline icon (24px, drawn with lines)
pub fn line(paths: &str, class: &str) -> Markup {
    PreEscaped(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 24 24" stroke-width="1.5" stroke="currentColor" aria-hidden="true" focusable="false" class="{class}">{paths}</svg>"#
    ))
}

/// A solid icon (24px)
pub fn solid(paths: &str, class: &str) -> Markup {
    PreEscaped(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" focusable="false" class="{class}">{paths}</svg>"#
    ))
}

/// A small solid icon (20px)
pub fn mini(paths: &str, class: &str) -> Markup {
    PreEscaped(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="currentColor" aria-hidden="true" focusable="false" class="{class}">{paths}</svg>"#
    ))
}
''')
open(sys.argv[2], 'w').write('\n'.join(out))

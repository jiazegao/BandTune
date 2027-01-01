//! Writes the plugin's page as a web page, to look at it without AstroBox. The colors and sizes
//! are those of the component kit that AstroBox uses (Radix Themes), copied by hand, so the real
//! page can differ in details.
use phone::page::{Kind, Style, View};

pub fn sheet(views: &[View]) -> String {
    let mut out = LOOK.to_owned();
    out += "<div style=\"display:flex;gap:28px;width:max-content\">";
    for view in views {
        out += "<div style=\"width:440px\">";
        html(view, &mut out);
        out += "</div>";
    }
    out + "</div>"
}

fn html(view: &View, out: &mut String) {
    let prop = |name: &str| {
        view.props
            .iter()
            .find(|(known, _)| *known == name)
            .map_or("", |(_, v)| v)
    };
    let (tag, class) = match view.kind {
        Kind::Div => ("div", String::new()),
        Kind::P => ("p", prop("class").to_owned()),
        Kind::Span => ("span", String::new()),
        Kind::Button => ("button", format!("{} {}", prop("variant"), prop("color"))),
        Kind::Card => ("section", String::new()),
        Kind::Badge => ("em", prop("color").to_owned()),
        Kind::Progress => ("div", "bar".into()),
        Kind::Separator => ("hr", String::new()),
        Kind::Checkbox => ("b", format!("tick {}", prop("checked"))),
        Kind::Switch => ("b", format!("switch {}", prop("checked"))),
        Kind::Slider => ("div", "slider".into()),
        Kind::Grid | Kind::Tabs | Kind::TabPanel => ("div", String::new()),
        Kind::TabList => ("nav", String::new()),
        Kind::Tab => ("a", String::new()),
    };
    let mut css = String::new();
    for style in &view.styles {
        css += &match style {
            Style::Row => "display:flex;flex-direction:row;".into(),
            Style::Column => "display:flex;flex-direction:column;".into(),
            Style::Gap(gap) => format!("gap:{gap}px;"),
            Style::PaddingY(by) => format!("padding-top:{by}px;padding-bottom:{by}px;"),
            Style::AlignCenter => "align-items:center;".into(),
            Style::Color(color) => format!("color:{color};"),
            Style::Size(size) => format!("font-size:{size}px;"),
            Style::Grow => "flex-grow:1;min-width:0;".into(),
            Style::Firm => "flex-shrink:0;".into(),
            Style::MaxWidth(width) => format!("max-width:{width}px;"),
            Style::Columns(least) => format!(
                "display:grid;grid-template-columns:repeat(auto-fit,minmax(min({least}px,100%),1fr));"
            ),
        };
    }
    let off = if view.disabled { " off" } else { "" };
    let size = if prop("size") == "1" && view.kind == Kind::Button {
        " small"
    } else {
        ""
    };
    let value = prop("value");
    *out += &format!("<{tag} class=\"{class}{off}{size}\" data-value=\"{value}\" style=\"{css}\">");
    if view.kind == Kind::Separator {
        return;
    }
    if view.kind == Kind::Slider {
        let percent = prop("value").parse::<f32>().unwrap() / prop("max").parse::<f32>().unwrap();
        *out += &format!("<i style=\"width:{}%\"></i>", percent * 100.0);
    }
    if view.kind == Kind::Progress {
        *out += &format!("<i style=\"width:{}%\"></i>", prop("value"));
    }
    *out += &view
        .text
        .as_deref()
        .unwrap_or("")
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    view.children.iter().for_each(|child| html(child, out));
    *out += &format!("</{tag}>");
}

const LOOK: &str = "<!doctype html><meta charset=utf-8><style>
:root{--gray-12:#202020;--gray-11:#646464;--red-11:#ce2c31;--green-11:#218358;--amber-11:#ab6400}
body{margin:0;padding:20px;background:#fcfcfc;font:14px/1.45 system-ui,'Segoe UI','Microsoft YaHei',sans-serif;width:460px}
p{margin:0}section{background:#fff;border:1px solid #e0e0e0;border-radius:12px;padding:16px}
hr{border:0;border-top:1px solid #e4e4e4;margin:0;width:100%}.rt-truncate{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.rt-r-weight-bold{font-weight:700}button{border:0;border-radius:6px;height:32px;padding:0 12px;font:500 14px system-ui,'Microsoft YaHei';}
.solid.blue{background:#0090ff;color:#fff}.soft.blue{background:#e1f0ff;color:#0d74ce}.soft.red{background:#feebec;color:#ce2c31}.soft.gray,.outline.gray{background:#f0f0f0;color:#646464}.ghost{background:none;color:#646464;padding:0 4px}
em{font:500 12px system-ui,'Microsoft YaHei';padding:3px 9px;border-radius:99px}em.green{background:#e6f6eb;color:#218358}em.gray{background:#f0f0f0;color:#646464}em.blue{background:#e6f4fe;color:#0d74ce}em.amber{background:#ffefd6;color:#ab6400}em.red{background:#feebec;color:#ce2c31}
.solid.red{background:#e5484d;color:#fff}b.tick{width:16px;height:16px;border-radius:4px;border:1px solid #bbb;box-sizing:border-box;background:#fff;color:#fff;font:700 12px/14px system-ui;text-align:center}b.tick.true{background:#0090ff;border-color:#0090ff}b.tick.true:after{content:'✓'}
button.small{height:24px;padding:0 8px;font-size:12px;border-radius:4px}.off{opacity:.45}nav{display:flex;border-bottom:1px solid #ddd}
a{padding:9px 12px;color:#646464}[data-value=songs]>nav>a[data-value=songs],[data-value=playlists]>nav>a[data-value=playlists],[data-value=sound]>nav>a[data-value=sound],[data-value=headphones]>nav>a[data-value=headphones]{color:#202020;font-weight:500;box-shadow:inset 0 -2px #0090ff}
b.switch{width:35px;height:20px;border-radius:20px;background:#ddd;position:relative}b.switch.true{background:#0090ff}b.switch:after{content:'';position:absolute;width:18px;height:18px;top:1px;left:1px;border-radius:9px;background:#fff}b.switch.true:after{left:16px}
.slider{height:8px;background:#e8e8e8;border-radius:9px}.slider i{display:block;height:100%;background:#0090ff;border-radius:9px;position:relative}.slider i:after{content:'';position:absolute;right:-8px;top:-4px;width:16px;height:16px;border-radius:9px;background:#fff;border:1px solid #bbb;box-sizing:border-box}
.bar{height:6px;background:#e8e8e8;border-radius:9px;overflow:hidden}.bar i{display:block;height:100%;background:#0090ff}</style>";

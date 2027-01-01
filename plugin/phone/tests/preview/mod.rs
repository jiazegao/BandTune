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
        };
    }
    *out += &format!("<{tag} class=\"{class}\" style=\"{css}\">");
    if view.kind == Kind::Separator {
        return;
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
.bar{height:6px;background:#e8e8e8;border-radius:9px;overflow:hidden}.bar i{display:block;height:100%;background:#0090ff}</style>";

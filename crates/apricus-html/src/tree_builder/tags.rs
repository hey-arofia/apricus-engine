use apricus_dom::Namespace;

pub fn html_default_scope(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html
        && matches!(
            name,
            "applet"
                | "caption"
                | "html"
                | "table"
                | "td"
                | "th"
                | "marquee"
                | "object"
                | "select"
                | "template"
        )
}

pub fn mathml_text_integration_point(ns: Namespace, name: &str) -> bool {
    ns == Namespace::MathMl && matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext")
}

pub fn svg_html_integration_point(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Svg && matches!(name, "foreignObject" | "desc" | "title")
}

pub fn default_scope(ns: Namespace, name: &str) -> bool {
    html_default_scope(ns, name)
        || mathml_text_integration_point(ns, name)
        || svg_html_integration_point(ns, name)
}

pub fn list_item_scope(ns: Namespace, name: &str) -> bool {
    default_scope(ns, name) || (ns == Namespace::Html && matches!(name, "ol" | "ul"))
}

pub fn button_scope(ns: Namespace, name: &str) -> bool {
    default_scope(ns, name) || (ns == Namespace::Html && name == "button")
}

pub fn table_scope(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "html" | "table" | "template")
}

pub fn table_body_context(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "tbody" | "tfoot" | "thead" | "template" | "html")
}

pub fn table_row_context(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "tr" | "template" | "html")
}

pub fn td_th(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "td" | "th")
}

pub fn cursory_implied_end(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html
        && matches!(
            name,
            "dd" | "dt" | "li" | "option" | "optgroup" | "p" | "rb" | "rp" | "rt" | "rtc"
        )
}

pub fn thorough_implied_end(ns: Namespace, name: &str) -> bool {
    cursory_implied_end(ns, name)
        || (ns == Namespace::Html
            && matches!(
                name,
                "caption" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
            ))
}

pub fn heading_tag(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

pub fn special_tag(ns: Namespace, name: &str) -> bool {
    if ns == Namespace::MathMl {
        return matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml");
    }
    if ns == Namespace::Svg {
        return matches!(name, "foreignObject" | "desc" | "title");
    }
    ns == Namespace::Html
        && matches!(
            name,
            "address"
                | "applet"
                | "area"
                | "article"
                | "aside"
                | "base"
                | "basefont"
                | "bgsound"
                | "blockquote"
                | "body"
                | "br"
                | "button"
                | "caption"
                | "center"
                | "col"
                | "colgroup"
                | "dd"
                | "details"
                | "dir"
                | "div"
                | "dl"
                | "dt"
                | "embed"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "frame"
                | "frameset"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "head"
                | "header"
                | "hgroup"
                | "hr"
                | "html"
                | "iframe"
                | "img"
                | "input"
                | "isindex"
                | "li"
                | "link"
                | "listing"
                | "main"
                | "marquee"
                | "menu"
                | "meta"
                | "nav"
                | "noembed"
                | "noframes"
                | "noscript"
                | "object"
                | "ol"
                | "p"
                | "param"
                | "plaintext"
                | "pre"
                | "script"
                | "search"
                | "section"
                | "select"
                | "source"
                | "style"
                | "summary"
                | "table"
                | "tbody"
                | "td"
                | "template"
                | "textarea"
                | "tfoot"
                | "th"
                | "thead"
                | "title"
                | "tr"
                | "track"
                | "ul"
                | "wbr"
                | "xmp"
        )
}

pub fn table_outer(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "table" | "tbody" | "tfoot" | "thead" | "tr")
}

pub fn table_body_outer(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "tbody" | "tfoot" | "thead")
}

pub fn close_list(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && name == "li"
}

pub fn close_defn(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "dd" | "dt")
}

pub fn extra_special(ns: Namespace, name: &str) -> bool {
    special_tag(ns, name) && !(ns == Namespace::Html && matches!(name, "address" | "div" | "p"))
}

pub fn foster_target(ns: Namespace, name: &str) -> bool {
    ns == Namespace::Html && matches!(name, "table" | "tbody" | "tfoot" | "thead" | "tr")
}

use super::tags::*;
use super::*;
use crate::tokenizer::RawKind;
use apricus_dom::{Namespace, QuirksMode};
use std::mem;

fn any_not_whitespace(text: &str) -> bool {
    text.chars().any(|c| !c.is_ascii_whitespace())
}

impl TreeBuilder {
    pub(super) fn step(&mut self, mode: InsertionMode, token: Token) -> ProcessResult {
        match mode {
            InsertionMode::Initial => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => ProcessResult::Done,
                Token::Comment(text) => self.append_comment_to_doc(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction_to_doc(target, data)
                }
                token => {
                    if !self.iframe_srcdoc {
                        self.set_quirks_mode(QuirksMode::Quirks);
                    }
                    ProcessResult::Reprocess(InsertionMode::BeforeHtml, token)
                }
            },
            InsertionMode::BeforeHtml => match token {
                Token::Comment(text) => self.append_comment_to_doc(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction_to_doc(target, data)
                }
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => ProcessResult::Done,
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.create_root(&tag.attrs);
                    self.mode = InsertionMode::BeforeHead;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(tag.name.as_str(), "head" | "body" | "html" | "br") =>
                {
                    self.create_root(&[]);
                    ProcessResult::Reprocess(InsertionMode::BeforeHead, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_end() => {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => {
                    self.create_root(&[]);
                    ProcessResult::Reprocess(InsertionMode::BeforeHead, token)
                }
            },
            InsertionMode::BeforeHead => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => ProcessResult::Done,
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "head" => {
                    let head = self.insert_element_for(&tag);
                    self.head_elem = Some(head);
                    self.mode = InsertionMode::InHead;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(tag.name.as_str(), "head" | "body" | "html" | "br") =>
                {
                    let head = self.insert_phantom("head");
                    self.head_elem = Some(head);
                    ProcessResult::Reprocess(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_end() => {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => {
                    let head = self.insert_phantom("head");
                    self.head_elem = Some(head);
                    ProcessResult::Reprocess(InsertionMode::InHead, token)
                }
            },
            InsertionMode::InHead => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, text) => self.append_text(text),
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "base" | "basefont" | "bgsound" | "link" | "meta"
                        ) =>
                {
                    self.insert_and_pop_element_for(&tag);
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "title" => {
                    self.parse_raw_data(&tag, RawKind::Rcdata)
                }
                Token::Tag(tag)
                    if tag.is_start() && matches!(tag.name.as_str(), "noframes" | "style") =>
                {
                    self.parse_raw_data(&tag, RawKind::Rawtext)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "noscript" => {
                    if !self.scripting_enabled {
                        self.insert_element_for(&tag);
                        self.mode = InsertionMode::InHeadNoscript;
                        ProcessResult::Done
                    } else {
                        self.parse_raw_data(&tag, RawKind::Rawtext)
                    }
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "script" => {
                    let elem = self.create_element_node(Namespace::Html, &tag.name, &tag.attrs);
                    self.insert_appropriately(InsertionChild::Node(elem), None);
                    self.push(elem);
                    self.to_raw_text_mode(RawKind::ScriptData)
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "head" => {
                    let _ = tag;
                    self.pop();
                    self.mode = InsertionMode::AfterHead;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end() && matches!(tag.name.as_str(), "body" | "html" | "br") =>
                {
                    self.pop();
                    ProcessResult::Reprocess(InsertionMode::AfterHead, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "template" => {
                    self.active_formatting.push(FormatEntry::Marker);
                    self.frameset_ok = false;
                    self.mode = InsertionMode::InTemplate;
                    self.template_modes.push(InsertionMode::InTemplate);
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "template" => {
                    let _ = tag;
                    if !self.in_html_elem_named("template") {
                        ProcessResult::Done
                    } else {
                        self.generate_implied_end_tags(thorough_implied_end);
                        self.expect_to_close("template");
                        self.clear_active_formatting_to_marker();
                        self.template_modes.pop();
                        self.mode = self.reset_insertion_mode();
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag) if (tag.is_start() && tag.name == "head") || tag.is_end() => {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => {
                    self.pop();
                    ProcessResult::Reprocess(InsertionMode::AfterHead, token)
                }
            },
            InsertionMode::InHeadNoscript => match token {
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "noscript" => {
                    let _ = tag;
                    self.pop();
                    self.mode = InsertionMode::InHead;
                    ProcessResult::Done
                }
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => {
                    self.step(InsertionMode::InHead, token)
                }
                Token::Comment(_) => self.step(InsertionMode::InHead, token),
                Token::ProcessingInstruction(_, _) => self.step(InsertionMode::InHead, token),
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style"
                        ) =>
                {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "br" => {
                    self.pop();
                    ProcessResult::Reprocess(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag)
                    if (tag.is_start() && matches!(tag.name.as_str(), "head" | "noscript"))
                        || tag.is_end() =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => {
                    self.pop();
                    ProcessResult::Reprocess(InsertionMode::InHead, token)
                }
            },
            InsertionMode::AfterHead => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, text) => self.append_text(text),
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "body" => {
                    self.insert_element_for(&tag);
                    self.frameset_ok = false;
                    self.mode = InsertionMode::InBody;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "frameset" => {
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InFrameset;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "base"
                                | "basefont"
                                | "bgsound"
                                | "link"
                                | "meta"
                                | "noframes"
                                | "script"
                                | "style"
                                | "template"
                                | "title"
                        ) =>
                {
                    let head = self.head_elem.expect("no head element");
                    self.push(head);
                    let result = self.step(InsertionMode::InHead, Token::Tag(tag));
                    self.remove_from_stack(head);
                    result
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "template" => {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag)
                    if tag.is_end() && matches!(tag.name.as_str(), "body" | "html" | "br") =>
                {
                    self.insert_phantom("body");
                    self.frameset_ok = true;
                    ProcessResult::Reprocess(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if (tag.is_start() && tag.name == "head") || tag.is_end() => {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => {
                    self.insert_phantom("body");
                    self.frameset_ok = true;
                    ProcessResult::Reprocess(InsertionMode::InBody, token)
                }
            },
            InsertionMode::InBody => match token {
                Token::NullCharacter => ProcessResult::Done,
                Token::Characters(_, text) => {
                    self.reconstruct_active_formatting_elements();
                    if any_not_whitespace(&text) {
                        self.frameset_ok = false;
                    }
                    self.append_text(text)
                }
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    if !self.in_html_elem_named("template") {
                        let top = self.html_elem();
                        self.add_attrs_if_missing(top, &tag.attrs);
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if (tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "base"
                                | "basefont"
                                | "bgsound"
                                | "link"
                                | "meta"
                                | "noframes"
                                | "script"
                                | "style"
                                | "template"
                                | "title"
                        ))
                        || (tag.is_end() && tag.name == "template") =>
                {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "body" => {
                    if let Some(body) = self.body_elem() {
                        if self.open_elems.len() != 1 && !self.in_html_elem_named("template") {
                            self.frameset_ok = false;
                            self.add_attrs_if_missing(body, &tag.attrs);
                        }
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "frameset" => {
                    if !self.frameset_ok {
                        return ProcessResult::Done;
                    }
                    let Some(body) = self.body_elem() else {
                        return ProcessResult::Done;
                    };
                    self.document.detach(body);
                    self.open_elems.truncate(1);
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InFrameset;
                    ProcessResult::Done
                }
                Token::Eof => {
                    if !self.template_modes.is_empty() {
                        self.step(InsertionMode::InTemplate, Token::Eof)
                    } else {
                        self.check_body_end();
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "body" => {
                    let _ = tag;
                    if self.in_scope_named(default_scope, "body") {
                        self.check_body_end();
                        self.mode = InsertionMode::AfterBody;
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "html" => {
                    if self.in_scope_named(default_scope, "body") {
                        self.check_body_end();
                        ProcessResult::Reprocess(InsertionMode::AfterBody, Token::Tag(tag))
                    } else {
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "address"
                                | "article"
                                | "aside"
                                | "blockquote"
                                | "center"
                                | "details"
                                | "dialog"
                                | "dir"
                                | "div"
                                | "dl"
                                | "fieldset"
                                | "figcaption"
                                | "figure"
                                | "footer"
                                | "header"
                                | "hgroup"
                                | "main"
                                | "nav"
                                | "ol"
                                | "p"
                                | "search"
                                | "section"
                                | "summary"
                                | "ul"
                                | "menu"
                        ) =>
                {
                    self.close_p_element_in_button_scope();
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && heading_tag(Namespace::Html, &tag.name) => {
                    self.close_p_element_in_button_scope();
                    if self.current_node_in(heading_tag) {
                        self.pop();
                    }
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start() && matches!(tag.name.as_str(), "pre" | "listing") =>
                {
                    self.close_p_element_in_button_scope();
                    self.insert_element_for(&tag);
                    self.ignore_lf = true;
                    self.frameset_ok = false;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "form" => {
                    let parsing_template = self.is_parsing_template_contents();
                    if !(self.form_elem.is_some() && !parsing_template) {
                        self.close_p_element_in_button_scope();
                        let elem = self.insert_element_for(&tag);
                        if !parsing_template {
                            self.form_elem = Some(elem);
                        }
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start() && matches!(tag.name.as_str(), "li" | "dd" | "dt") =>
                {
                    let list = tag.name == "li";
                    self.frameset_ok = false;
                    let mut to_close = None;
                    let count = self.open_elems.len();
                    for index in (0..count).rev() {
                        let node = self.open_elems[index];
                        let Some((namespace, name)) = self.elem_name(node) else {
                            continue;
                        };
                        let name = name.to_owned();
                        let can_close = if list {
                            close_list(namespace, &name)
                        } else {
                            close_defn(namespace, &name)
                        };
                        if can_close {
                            to_close = Some(name);
                            break;
                        }
                        if extra_special(namespace, &name) {
                            break;
                        }
                    }
                    if let Some(name) = to_close {
                        self.generate_implied_end_except(&name);
                        self.expect_to_close(&name);
                    }
                    self.close_p_element_in_button_scope();
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "plaintext" => {
                    self.close_p_element_in_button_scope();
                    self.insert_element_for(&tag);
                    ProcessResult::ToPlaintext
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "button" => {
                    if self.in_scope_named(default_scope, "button") {
                        self.generate_implied_end_tags(cursory_implied_end);
                        self.pop_until_named("button");
                    }
                    self.reconstruct_active_formatting_elements();
                    self.insert_element_for(&tag);
                    self.frameset_ok = false;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "address"
                                | "article"
                                | "aside"
                                | "blockquote"
                                | "button"
                                | "center"
                                | "details"
                                | "dialog"
                                | "dir"
                                | "div"
                                | "dl"
                                | "fieldset"
                                | "figcaption"
                                | "figure"
                                | "footer"
                                | "header"
                                | "hgroup"
                                | "listing"
                                | "main"
                                | "menu"
                                | "nav"
                                | "ol"
                                | "pre"
                                | "search"
                                | "section"
                                | "select"
                                | "summary"
                                | "ul"
                        ) =>
                {
                    if self.in_scope_named(default_scope, &tag.name) {
                        self.generate_implied_end_tags(cursory_implied_end);
                        self.expect_to_close(&tag.name);
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "form" => {
                    self.close_form_end_tag();
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "option" => {
                    let option_in_stack = self
                        .open_elems
                        .iter()
                        .find(|&&elem| self.html_elem_named(elem, "option"))
                        .copied();
                    self.process_end_tag_in_body(&tag);
                    if let Some(option) = option_in_stack {
                        if !self.open_elems.iter().any(|&elem| elem == option) {
                            self.maybe_clone_an_option_into_selectedcontent(option);
                        }
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "p" => {
                    if !self.in_scope_named(button_scope, "p") {
                        self.insert_phantom("p");
                    }
                    self.close_p_element();
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end() && matches!(tag.name.as_str(), "li" | "dd" | "dt") =>
                {
                    let in_scope = if tag.name == "li" {
                        self.in_scope_named(list_item_scope, &tag.name)
                    } else {
                        self.in_scope_named(default_scope, &tag.name)
                    };
                    if in_scope {
                        self.generate_implied_end_except(&tag.name);
                        self.expect_to_close(&tag.name);
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && heading_tag(Namespace::Html, &tag.name) => {
                    if self.in_scope(default_scope, |node| self.elem_in(node, heading_tag)) {
                        self.generate_implied_end_tags(cursory_implied_end);
                        self.pop_until(heading_tag);
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "a" => {
                    self.handle_misnested_a_tags(&tag);
                    self.reconstruct_active_formatting_elements();
                    self.create_formatting_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "b" | "big"
                                | "code"
                                | "em"
                                | "font"
                                | "i"
                                | "s"
                                | "small"
                                | "strike"
                                | "strong"
                                | "tt"
                                | "u"
                        ) =>
                {
                    self.reconstruct_active_formatting_elements();
                    self.create_formatting_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "nobr" => {
                    self.reconstruct_active_formatting_elements();
                    if self.in_scope_named(default_scope, "nobr") {
                        self.adoption_agency("nobr");
                        self.reconstruct_active_formatting_elements();
                    }
                    self.create_formatting_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "a" | "b"
                                | "big"
                                | "code"
                                | "em"
                                | "font"
                                | "i"
                                | "nobr"
                                | "s"
                                | "small"
                                | "strike"
                                | "strong"
                                | "tt"
                                | "u"
                        ) =>
                {
                    self.adoption_agency(&tag.name);
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(tag.name.as_str(), "applet" | "marquee" | "object") =>
                {
                    self.reconstruct_active_formatting_elements();
                    self.insert_element_for(&tag);
                    self.active_formatting.push(FormatEntry::Marker);
                    self.frameset_ok = false;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(tag.name.as_str(), "applet" | "marquee" | "object") =>
                {
                    if self.in_scope_named(default_scope, &tag.name) {
                        self.generate_implied_end_tags(cursory_implied_end);
                        self.expect_to_close(&tag.name);
                        self.clear_active_formatting_to_marker();
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "table" => {
                    if self.quirks_mode != QuirksMode::Quirks {
                        self.close_p_element_in_button_scope();
                    }
                    self.insert_element_for(&tag);
                    self.frameset_ok = false;
                    self.mode = InsertionMode::InTable;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "br" => {
                    let start = Tag {
                        kind: TagKind::Start,
                        name: tag.name,
                        self_closing: false,
                        attrs: Vec::new(),
                    };
                    self.step(InsertionMode::InBody, Token::Tag(start))
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "area" | "br" | "embed" | "img" | "keygen" | "wbr"
                        ) =>
                {
                    self.reconstruct_active_formatting_elements();
                    self.insert_and_pop_element_for(&tag);
                    self.frameset_ok = false;
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "input" => {
                    if self.is_fragment()
                        && self
                            .context_elem
                            .is_some_and(|ctx| self.html_elem_named(ctx, "select"))
                    {
                        return ProcessResult::Done;
                    }
                    if self.in_scope_named(default_scope, "select") {
                        self.pop_until_named("select");
                    }
                    let is_hidden = self.is_type_hidden(&tag);
                    self.reconstruct_active_formatting_elements();
                    self.insert_and_pop_element_for(&tag);
                    if !is_hidden {
                        self.frameset_ok = false;
                    }
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(tag.name.as_str(), "param" | "source" | "track") =>
                {
                    self.insert_and_pop_element_for(&tag);
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "hr" => {
                    self.close_p_element_in_button_scope();
                    if self.in_scope_named(default_scope, "select") {
                        self.generate_implied_end_tags(cursory_implied_end);
                    }
                    self.insert_and_pop_element_for(&tag);
                    self.frameset_ok = false;
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "image" => {
                    let start = Tag {
                        kind: TagKind::Start,
                        name: "img".to_owned(),
                        self_closing: tag.self_closing,
                        attrs: tag.attrs,
                    };
                    self.step(InsertionMode::InBody, Token::Tag(start))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "textarea" => {
                    self.ignore_lf = true;
                    self.frameset_ok = false;
                    self.parse_raw_data(&tag, RawKind::Rcdata)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "xmp" => {
                    self.close_p_element_in_button_scope();
                    self.reconstruct_active_formatting_elements();
                    self.frameset_ok = false;
                    self.parse_raw_data(&tag, RawKind::Rawtext)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "iframe" => {
                    self.frameset_ok = false;
                    self.parse_raw_data(&tag, RawKind::Rawtext)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "noembed" => {
                    self.parse_raw_data(&tag, RawKind::Rawtext)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "select" => {
                    if self.is_fragment()
                        && self
                            .context_elem
                            .is_some_and(|ctx| self.html_elem_named(ctx, "select"))
                    {
                    } else if self.in_scope_named(default_scope, "select") {
                        self.pop_until_named("select");
                    } else {
                        self.reconstruct_active_formatting_elements();
                        self.insert_element_for(&tag);
                        self.frameset_ok = false;
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "option" => {
                    if self.in_scope_named(default_scope, "select") {
                        self.generate_implied_end_except("optgroup");
                    } else if self.current_node_named("option") {
                        self.pop();
                    }
                    self.reconstruct_active_formatting_elements();
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "optgroup" => {
                    if self.in_scope_named(default_scope, "select") {
                        self.generate_implied_end_tags(cursory_implied_end);
                    } else if self.current_node_named("option") {
                        self.pop();
                    }
                    self.reconstruct_active_formatting_elements();
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && matches!(tag.name.as_str(), "rb" | "rtc") => {
                    if self.in_scope_named(default_scope, "ruby") {
                        self.generate_implied_end_tags(cursory_implied_end);
                    }
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && matches!(tag.name.as_str(), "rp" | "rt") => {
                    if self.in_scope_named(default_scope, "ruby") {
                        self.generate_implied_end_except("rtc");
                    }
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "math" => {
                    self.reconstruct_active_formatting_elements();
                    self.enter_foreign(tag, Namespace::MathMl)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "svg" => {
                    self.reconstruct_active_formatting_elements();
                    self.enter_foreign(tag, Namespace::Svg)
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "caption"
                                | "col"
                                | "colgroup"
                                | "frame"
                                | "head"
                                | "tbody"
                                | "td"
                                | "tfoot"
                                | "th"
                                | "thead"
                                | "tr"
                        ) =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() => {
                    if self.scripting_enabled && tag.name == "noscript" {
                        self.parse_raw_data(&tag, RawKind::Rawtext)
                    } else {
                        self.reconstruct_active_formatting_elements();
                        self.insert_element_for(&tag);
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag) if tag.is_end() => {
                    self.process_end_tag_in_body(&tag);
                    ProcessResult::Done
                }
                _ => ProcessResult::Done,
            },
            InsertionMode::Text => match token {
                Token::Characters(_, text) => self.append_text(text),
                Token::Eof => {
                    self.pop();
                    let orig = self.orig_mode.take().expect("missing original mode");
                    ProcessResult::Reprocess(orig, Token::Eof)
                }
                Token::Tag(tag) if tag.is_end() => {
                    let node = self.pop();
                    self.mode = self.orig_mode.take().expect("missing original mode");
                    if tag.name == "script" {
                        ProcessResult::Script(node)
                    } else {
                        ProcessResult::Done
                    }
                }
                _ => ProcessResult::Done,
            },
            InsertionMode::InTable => match token {
                Token::NullCharacter | Token::Characters(_, _) => {
                    self.process_chars_in_table(token)
                }
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "caption" => {
                    self.pop_until_current(table_scope);
                    self.active_formatting.push(FormatEntry::Marker);
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InCaption;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "colgroup" => {
                    self.pop_until_current(table_scope);
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InColumnGroup;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "col" => {
                    self.pop_until_current(table_scope);
                    self.insert_phantom("colgroup");
                    ProcessResult::Reprocess(InsertionMode::InColumnGroup, Token::Tag(tag))
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(tag.name.as_str(), "tbody" | "tfoot" | "thead") =>
                {
                    self.pop_until_current(table_scope);
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InTableBody;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start() && matches!(tag.name.as_str(), "td" | "th" | "tr") =>
                {
                    self.pop_until_current(table_scope);
                    self.insert_phantom("tbody");
                    ProcessResult::Reprocess(InsertionMode::InTableBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "table" => {
                    if self.in_scope_named(table_scope, "table") {
                        self.pop_until_named("table");
                        let mode = self.reset_insertion_mode();
                        ProcessResult::Reprocess(mode, Token::Tag(tag))
                    } else {
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "table" => {
                    let _ = tag;
                    if self.in_scope_named(table_scope, "table") {
                        self.pop_until_named("table");
                        self.mode = self.reset_insertion_mode();
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "body"
                                | "caption"
                                | "col"
                                | "colgroup"
                                | "html"
                                | "tbody"
                                | "td"
                                | "tfoot"
                                | "th"
                                | "thead"
                                | "tr"
                        ) =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if (tag.is_start()
                        && matches!(tag.name.as_str(), "style" | "script" | "template"))
                        || (tag.is_end() && tag.name == "template") =>
                {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "input" => {
                    if self.is_type_hidden(&tag) {
                        self.insert_and_pop_element_for(&tag);
                        ProcessResult::DoneAckSelfClosing
                    } else {
                        self.foster_parent_in_body(Token::Tag(tag))
                    }
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "form" => {
                    let parsing_template = self.is_parsing_template_contents();
                    if !(self.form_elem.is_some() && !parsing_template) {
                        let elem = self.insert_and_pop_element_for(&tag);
                        if !parsing_template {
                            self.form_elem = Some(elem);
                        }
                    }
                    ProcessResult::Done
                }
                Token::Eof => self.step(InsertionMode::InBody, Token::Eof),
                token => self.foster_parent_in_body(token),
            },
            InsertionMode::InTableText => match token {
                Token::NullCharacter => ProcessResult::Done,
                Token::Characters(split, text) => {
                    self.pending_table_text.push((split, text));
                    ProcessResult::Done
                }
                token => {
                    let pending = mem::take(&mut self.pending_table_text);
                    let contains_nonspace = pending.iter().any(|(split, text)| match split {
                        SplitStatus::Whitespace => false,
                        SplitStatus::NotWhitespace => true,
                        SplitStatus::NotSplit => any_not_whitespace(text),
                    });
                    if contains_nonspace {
                        for (split, text) in pending {
                            let _ = self.foster_parent_in_body(Token::Characters(split, text));
                        }
                    } else {
                        for (_, text) in pending {
                            let _ = self.append_text(text);
                        }
                    }
                    let orig = self.orig_mode.take().expect("missing original mode");
                    ProcessResult::Reprocess(orig, token)
                }
            },
            InsertionMode::InCaption => match token {
                Token::Tag(tag)
                    if (tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "caption"
                                | "col"
                                | "colgroup"
                                | "tbody"
                                | "td"
                                | "tfoot"
                                | "th"
                                | "thead"
                                | "tr"
                        ))
                        || (tag.is_end() && matches!(tag.name.as_str(), "table" | "caption")) =>
                {
                    if self.in_scope_named(table_scope, "caption") {
                        self.generate_implied_end_tags(cursory_implied_end);
                        self.expect_to_close("caption");
                        self.clear_active_formatting_to_marker();
                        if tag.is_end() && tag.name == "caption" {
                            self.mode = InsertionMode::InTable;
                            ProcessResult::Done
                        } else {
                            ProcessResult::Reprocess(InsertionMode::InTable, Token::Tag(tag))
                        }
                    } else {
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "body"
                                | "col"
                                | "colgroup"
                                | "html"
                                | "tbody"
                                | "td"
                                | "tfoot"
                                | "th"
                                | "thead"
                                | "tr"
                        ) =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => self.step(InsertionMode::InBody, token),
            },
            InsertionMode::InColumnGroup => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, text) => self.append_text(text),
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "col" => {
                    self.insert_and_pop_element_for(&tag);
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "colgroup" => {
                    let _ = tag;
                    if self.current_node_named("colgroup") {
                        self.pop();
                        self.mode = InsertionMode::InTable;
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "col" => {
                    let _ = tag;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if (tag.is_start() && tag.name == "template")
                        || (tag.is_end() && tag.name == "template") =>
                {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Eof => self.step(InsertionMode::InBody, Token::Eof),
                token => {
                    if self.current_node_named("colgroup") {
                        self.pop();
                        ProcessResult::Reprocess(InsertionMode::InTable, token)
                    } else {
                        ProcessResult::Done
                    }
                }
            },
            InsertionMode::InTableBody => match token {
                Token::Tag(tag) if tag.is_start() && tag.name == "tr" => {
                    self.pop_until_current(table_body_context);
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InRow;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && matches!(tag.name.as_str(), "th" | "td") => {
                    self.pop_until_current(table_body_context);
                    self.insert_phantom("tr");
                    ProcessResult::Reprocess(InsertionMode::InRow, Token::Tag(tag))
                }
                Token::Tag(tag)
                    if tag.is_end() && matches!(tag.name.as_str(), "tbody" | "tfoot" | "thead") =>
                {
                    if self.in_scope_named(table_scope, &tag.name) {
                        self.pop_until_current(table_body_context);
                        self.pop();
                        self.mode = InsertionMode::InTable;
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if (tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead"
                        ))
                        || (tag.is_end() && tag.name == "table") =>
                {
                    if !self.in_scope(table_scope, |node| self.elem_in(node, table_body_outer)) {
                        ProcessResult::Done
                    } else {
                        self.pop_until_current(table_body_context);
                        self.pop();
                        ProcessResult::Reprocess(InsertionMode::InTable, Token::Tag(tag))
                    }
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr"
                        ) =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => self.step(InsertionMode::InTable, token),
            },
            InsertionMode::InRow => match token {
                Token::Tag(tag) if tag.is_start() && matches!(tag.name.as_str(), "th" | "td") => {
                    self.pop_until_current(table_row_context);
                    self.insert_element_for(&tag);
                    self.mode = InsertionMode::InCell;
                    self.active_formatting.push(FormatEntry::Marker);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "tr" => {
                    let _ = tag;
                    if self.in_scope_named(table_scope, "tr") {
                        self.pop_until_current(table_row_context);
                        self.pop();
                        self.mode = InsertionMode::InTableBody;
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if (tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr"
                        ))
                        || (tag.is_end() && tag.name == "table") =>
                {
                    if self.in_scope_named(table_scope, "tr") {
                        self.pop_until_current(table_row_context);
                        self.pop();
                        ProcessResult::Reprocess(InsertionMode::InTableBody, Token::Tag(tag))
                    } else {
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag)
                    if tag.is_end() && matches!(tag.name.as_str(), "tbody" | "tfoot" | "thead") =>
                {
                    if self.in_scope_named(table_scope, &tag.name) {
                        if self.in_scope_named(table_scope, "tr") {
                            self.pop_until_current(table_row_context);
                            self.pop();
                            ProcessResult::Reprocess(InsertionMode::InTableBody, Token::Tag(tag))
                        } else {
                            ProcessResult::Done
                        }
                    } else {
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th"
                        ) =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                token => self.step(InsertionMode::InTable, token),
            },
            InsertionMode::InCell => match token {
                Token::Tag(tag) if tag.is_end() && matches!(tag.name.as_str(), "td" | "th") => {
                    if self.in_scope_named(table_scope, &tag.name) {
                        self.generate_implied_end_tags(cursory_implied_end);
                        self.expect_to_close(&tag.name);
                        self.clear_active_formatting_to_marker();
                        self.mode = InsertionMode::InRow;
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "caption"
                                | "col"
                                | "colgroup"
                                | "tbody"
                                | "td"
                                | "tfoot"
                                | "th"
                                | "thead"
                                | "tr"
                        ) =>
                {
                    if self.in_scope(table_scope, |node| self.elem_in(node, td_th)) {
                        self.close_the_cell();
                        ProcessResult::Reprocess(InsertionMode::InRow, Token::Tag(tag))
                    } else {
                        ProcessResult::Done
                    }
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "body" | "caption" | "col" | "colgroup" | "html"
                        ) =>
                {
                    let _ = tag;
                    ProcessResult::Done
                }
                Token::Tag(tag)
                    if tag.is_end()
                        && matches!(
                            tag.name.as_str(),
                            "table" | "tbody" | "tfoot" | "thead" | "tr"
                        ) =>
                {
                    if self.in_scope_named(table_scope, &tag.name) {
                        self.close_the_cell();
                        ProcessResult::Reprocess(InsertionMode::InRow, Token::Tag(tag))
                    } else {
                        ProcessResult::Done
                    }
                }
                token => self.step(InsertionMode::InBody, token),
            },
            InsertionMode::InTemplate => match token {
                Token::Characters(_, _)
                | Token::Comment(_)
                | Token::ProcessingInstruction(_, _) => self.step(InsertionMode::InBody, token),
                Token::Tag(tag)
                    if (tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "base"
                                | "basefont"
                                | "bgsound"
                                | "link"
                                | "meta"
                                | "noframes"
                                | "script"
                                | "style"
                                | "template"
                                | "title"
                        ))
                        || (tag.is_end() && tag.name == "template") =>
                {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Tag(tag)
                    if tag.is_start()
                        && matches!(
                            tag.name.as_str(),
                            "caption" | "colgroup" | "tbody" | "tfoot" | "thead"
                        ) =>
                {
                    self.template_modes.pop();
                    self.template_modes.push(InsertionMode::InTable);
                    ProcessResult::Reprocess(InsertionMode::InTable, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "col" => {
                    self.template_modes.pop();
                    self.template_modes.push(InsertionMode::InColumnGroup);
                    ProcessResult::Reprocess(InsertionMode::InColumnGroup, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "tr" => {
                    self.template_modes.pop();
                    self.template_modes.push(InsertionMode::InTableBody);
                    ProcessResult::Reprocess(InsertionMode::InTableBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && matches!(tag.name.as_str(), "td" | "th") => {
                    self.template_modes.pop();
                    self.template_modes.push(InsertionMode::InRow);
                    ProcessResult::Reprocess(InsertionMode::InRow, Token::Tag(tag))
                }
                Token::Eof => {
                    if !self.in_html_elem_named("template") {
                        ProcessResult::Done
                    } else {
                        let _ = self.pop_until_named("template");
                        self.clear_active_formatting_to_marker();
                        self.template_modes.pop();
                        let mode = self.reset_insertion_mode();
                        self.mode = mode;
                        ProcessResult::Reprocess(mode, Token::Eof)
                    }
                }
                Token::Tag(tag) if tag.is_start() => {
                    self.template_modes.pop();
                    self.template_modes.push(InsertionMode::InBody);
                    ProcessResult::Reprocess(InsertionMode::InBody, Token::Tag(tag))
                }
                _ => ProcessResult::Done,
            },
            InsertionMode::AfterBody => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => {
                    self.step(InsertionMode::InBody, token)
                }
                Token::Comment(text) => self.append_comment_to_html(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction_to_html(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "html" => {
                    let _ = tag;
                    if !self.is_fragment() {
                        self.mode = InsertionMode::AfterAfterBody;
                    }
                    ProcessResult::Done
                }
                Token::Eof => ProcessResult::Done,
                token => ProcessResult::Reprocess(InsertionMode::InBody, token),
            },
            InsertionMode::InFrameset => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, text) => self.append_text(text),
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "frameset" => {
                    self.insert_element_for(&tag);
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "frameset" => {
                    let _ = tag;
                    if self.open_elems.len() == 1 {
                    } else {
                        self.pop();
                        if !self.is_fragment() && !self.current_node_named("frameset") {
                            self.mode = InsertionMode::AfterFrameset;
                        }
                    }
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "frame" => {
                    self.insert_and_pop_element_for(&tag);
                    ProcessResult::DoneAckSelfClosing
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "noframes" => {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Eof => ProcessResult::Done,
                _ => ProcessResult::Done,
            },
            InsertionMode::AfterFrameset => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, text) => self.append_text(text),
                Token::Comment(text) => self.append_comment(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Tag(tag) if tag.is_end() && tag.name == "html" => {
                    let _ = tag;
                    self.mode = InsertionMode::AfterAfterFrameset;
                    ProcessResult::Done
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "noframes" => {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                Token::Eof => ProcessResult::Done,
                _ => ProcessResult::Done,
            },
            InsertionMode::AfterAfterBody => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => {
                    self.step(InsertionMode::InBody, token)
                }
                Token::Comment(text) => self.append_comment_to_doc(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction_to_doc(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Eof => ProcessResult::Done,
                token => ProcessResult::Reprocess(InsertionMode::InBody, token),
            },
            InsertionMode::AfterAfterFrameset => match token {
                Token::Characters(SplitStatus::NotSplit, text) => {
                    ProcessResult::SplitWhitespace(text)
                }
                Token::Characters(SplitStatus::Whitespace, _) => {
                    self.step(InsertionMode::InBody, token)
                }
                Token::Comment(text) => self.append_comment_to_doc(text),
                Token::ProcessingInstruction(target, data) => {
                    self.append_processing_instruction_to_doc(target, data)
                }
                Token::Tag(tag) if tag.is_start() && tag.name == "html" => {
                    self.step(InsertionMode::InBody, Token::Tag(tag))
                }
                Token::Eof => ProcessResult::Done,
                Token::Tag(tag) if tag.is_start() && tag.name == "noframes" => {
                    self.step(InsertionMode::InHead, Token::Tag(tag))
                }
                _ => ProcessResult::Done,
            },
        }
    }

    pub(super) fn step_foreign(&mut self, token: Token) -> ProcessResult {
        match token {
            Token::NullCharacter => self.append_text("\u{fffd}".to_owned()),
            Token::Characters(_, text) => {
                if any_not_whitespace(&text) {
                    self.frameset_ok = false;
                }
                self.append_text(text)
            }
            Token::Comment(text) => self.append_comment(text),
            Token::ProcessingInstruction(target, data) => {
                self.append_processing_instruction(target, data)
            }
            Token::Tag(tag)
                if tag.is_start()
                    && matches!(
                        tag.name.as_str(),
                        "b" | "big"
                            | "blockquote"
                            | "body"
                            | "br"
                            | "center"
                            | "code"
                            | "dd"
                            | "div"
                            | "dl"
                            | "dt"
                            | "em"
                            | "embed"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                            | "head"
                            | "hr"
                            | "i"
                            | "img"
                            | "li"
                            | "listing"
                            | "menu"
                            | "meta"
                            | "nobr"
                            | "ol"
                            | "p"
                            | "pre"
                            | "ruby"
                            | "s"
                            | "small"
                            | "span"
                            | "strong"
                            | "strike"
                            | "sub"
                            | "sup"
                            | "table"
                            | "tt"
                            | "u"
                            | "ul"
                            | "var"
                    ) =>
            {
                self.unexpected_start_tag_in_foreign_content(tag)
            }
            Token::Tag(tag) if tag.is_end() && matches!(tag.name.as_str(), "br" | "p") => {
                self.unexpected_start_tag_in_foreign_content(tag)
            }
            Token::Tag(tag) if tag.is_start() && tag.name == "font" => {
                let breakout = tag.attrs.iter().any(|attribute| {
                    attribute.namespace == Namespace::None
                        && matches!(attribute.name.as_str(), "color" | "face" | "size")
                });
                if breakout {
                    self.unexpected_start_tag_in_foreign_content(tag)
                } else {
                    self.foreign_start_tag(tag)
                }
            }
            Token::Tag(tag) if tag.is_start() => self.foreign_start_tag(tag),
            Token::Tag(tag) if tag.is_end() => {
                let mut first = true;
                let mut stack_idx = self.open_elems.len() - 1;
                loop {
                    if stack_idx == 0 {
                        return ProcessResult::Done;
                    }
                    let node = self.open_elems[stack_idx];
                    let (is_html, eq) = match self.elem_name(node) {
                        Some((namespace, name)) => (
                            namespace == Namespace::Html,
                            name.eq_ignore_ascii_case(&tag.name),
                        ),
                        None => (false, false),
                    };
                    if !first && is_html {
                        let mode = self.mode;
                        return self.step(mode, Token::Tag(tag));
                    }
                    if eq {
                        self.open_elems.truncate(stack_idx);
                        return ProcessResult::Done;
                    }
                    first = false;
                    stack_idx -= 1;
                }
            }
            _ => ProcessResult::Done,
        }
    }

    fn close_form_end_tag(&mut self) {
        if !self.is_parsing_template_contents() {
            let Some(node) = self.form_elem.take() else {
                return;
            };
            if !self.in_scope(default_scope, |elem| elem == node) {
                return;
            }
            self.generate_implied_end_tags(cursory_implied_end);
            self.remove_from_stack(node);
        } else {
            if !self.in_scope_named(default_scope, "form") {
                return;
            }
            self.generate_implied_end_tags(cursory_implied_end);
            self.pop_until_named("form");
        }
    }
}

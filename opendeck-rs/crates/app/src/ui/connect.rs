//! Hộp "Tài khoản AI" (connect.js + connect.css): hỗ trợ CLI (Claude, ChatGPT)
//! và REST API trực tiếp (Gemini, OpenAI-compatible/OpenRouter/DeepSeek, Ollama/LM Studio offline, Claude API).

use super::style::*;
use crate::app::{Ac, App, Msg};
use iced::widget::{button, checkbox, column, container, mouse_area, pick_list, row, scrollable, text, text_input, Column, Row, Space};
use iced::{Alignment, Border, Color, Element, Length};
use serde_json::Value;

fn who(p: &str) -> (&'static str, &'static str) {
    match p {
        "claude" => ("Claude", "Đăng nhập bằng tài khoản Claude CLI (gói Pro hoặc Max)"),
        "codex" => ("ChatGPT", "Đăng nhập bằng tài khoản ChatGPT CLI"),
        "gemini" => ("Gemini", "Dùng khoá Gemini API, lấy miễn phí bằng tài khoản Google"),
        "openai" => ("OpenAI / API", "OpenAI, OpenRouter, DeepSeek hoặc bất kỳ API tương thích OpenAI nào"),
        "ollama" => ("Ollama / LM Studio", "Chạy AI offline miễn phí trên máy (không cần khoá API)"),
        "anthropic" => ("Claude API", "Gọi trực tiếp Anthropic Messages API (không cần cài CLI)"),
        _ => ("AI", ""),
    }
}

fn def_model(p: &str) -> &'static str {
    match p {
        "claude" => "theo Claude Code",
        "codex" => "theo ChatGPT",
        "gemini" => "gemini-flash-latest",
        "openai" => "gpt-4.1-mini",
        "ollama" => "qwen2.5:7b",
        "anthropic" => "claude-sonnet-4-5",
        _ => "mặc định",
    }
}

fn key_link_label(p: &str) -> &'static str {
    match p {
        "gemini" => "Mở Google AI Studio để lấy khoá",
        "openai" => "Mở trang API Keys của OpenAI",
        "anthropic" => "Mở trang API Keys của Anthropic",
        "ollama" => "Tải Ollama (nếu chưa cài)",
        _ => "Lấy khoá API",
    }
}

fn b<'a>(t: &'a str, pri: bool, m: Option<Msg>) -> Element<'a, Msg> {
    let w = button(text(t).size(14).font(SEMI)).padding([10, 16]).style(move |_, s| {
        let p = pal();
        let hov = matches!(s, button::Status::Hovered);
        let dis = matches!(s, button::Status::Disabled);
        let (bg, fg, line) = if pri {
            (if hov { p.acc2 } else { p.acc }, Color::WHITE, p.acc)
        } else {
            (if hov { p.hov } else { p.surface }, p.ink, p.line2)
        };
        button::Style { background: Some(bg.into()), text_color: if dis { p.muted2 } else { fg }, border: Border { color: line, width: 1.0, radius: 10.0.into() }, ..Default::default() }
    });
    match m { Some(m) => w.on_press(m).into(), None => w.into() }
}

fn link<'a>(t: impl Into<String>, red: bool, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    button(text(t.into()).size(14).color(if red { p.danger } else { p.blue })).padding([6, 4]).style(|_, _| button::Style::default()).on_press(m).into()
}

fn err<'a>(e: &str) -> Element<'a, Msg> {
    let p = pal();
    container(text(e.to_string()).size(13.5).color(p.danger)).padding([9, 12]).width(Length::Fill).style(panel(p.danger_bg, 9.0, Some(p.danger_line))).into()
}

fn field<'a>(ph: &'a str, v: &'a str, secure: bool, on: impl Fn(String) -> Msg + 'a, submit: Msg) -> Element<'a, Msg> {
    text_input(ph, v).secure(secure).on_input(on).on_submit(submit).padding([10, 12]).size(14).width(Length::Fill).style(input).into()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Opt { id: String, label: String }
impl std::fmt::Display for Opt { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.label) } }

fn styled_pick<'a>(opts: Vec<Opt>, sel: Option<Opt>, on: impl Fn(Opt) -> Msg + 'a) -> Element<'a, Msg> {
    pick_list(opts, sel, on).text_size(13.5).padding([6, 10]).menu_style(menu_style).style(|t, st| {
        let p = pal();
        let mut x = pick_list::default(t, st);
        x.background = p.surface2.into();
        x.border = Border { color: p.line2, width: 1.0, radius: 8.0.into() };
        x.text_color = p.ink;
        x.handle_color = p.muted;
        x
    }).into()
}

/// Thẻ cấu hình Hybrid Smart Routing (2 slot thủ công + tự định tuyến + chế độ máy yếu + ngưỡng token).
fn router_box(a: &App) -> Element<'_, Msg> {
    let pl = pal();
    let auto_on = a.prefs.ai_auto_route();
    let low_spec = a.prefs.low_spec_mode();
    let strong_cur = a.prefs.ai_slot_strong().unwrap_or_default();
    let fast_cur = a.prefs.ai_slot_fast().unwrap_or_default();
    let thr_val = if a.ai.threshold_in.is_empty() {
        a.prefs.ai_confirm_threshold().to_string()
    } else {
        a.ai.threshold_in.clone()
    };

    let mut slot_opts = vec![Opt { id: String::new(), label: "Tự động chọn theo tác vụ".into() }];
    for x in &a.ai.accounts {
        if !x["status"]["loggedIn"].as_bool().unwrap_or(false) {
            continue;
        }
        let id = x["id"].as_str().unwrap_or("").to_string();
        let lbl = x["label"].as_str().unwrap_or(&id).to_string();
        let cur_m = x["model"].as_str().filter(|m| !m.is_empty());
        let acc_lbl = match cur_m {
            Some(m) => format!("{lbl} ({m})"),
            None => lbl.clone(),
        };
        slot_opts.push(Opt { id: id.clone(), label: acc_lbl });
        if let Some(models) = a.ai.conn.models.get(&id) {
            for (mid, mname) in models.iter().take(6) {
                slot_opts.push(Opt {
                    id: format!("{id}::{mid}"),
                    label: format!("{lbl} · {mname}"),
                });
            }
        }
    }
    if !strong_cur.is_empty() && !slot_opts.iter().any(|o| o.id == strong_cur) {
        slot_opts.push(Opt { id: strong_cur.clone(), label: strong_cur.clone() });
    }
    if !fast_cur.is_empty() && !slot_opts.iter().any(|o| o.id == fast_cur) {
        slot_opts.push(Opt { id: fast_cur.clone(), label: fast_cur.clone() });
    }
    let strong_sel = slot_opts.iter().find(|o| o.id == strong_cur).cloned();
    let fast_sel = slot_opts.iter().find(|o| o.id == fast_cur).cloned();

    let col = column![
        text("Định tuyến thông minh & Đồng hồ token").size(15.5).font(SEMI).color(pl.ink),
        text("Không đặt 2 slot thì app tự chọn model rẻ nhất cho tác vụ nhẹ và tự nâng model mạnh trong cùng họ API Key cho thiết kế.").size(12.5).color(pl.muted),
        row![
            checkbox(auto_on).label("Tự động định tuyến theo tác vụ").text_size(13.5).on_toggle(|v| Msg::Ac(Ac::AutoRoute(v))),
            Space::new().width(Length::Fill),
            checkbox(low_spec).label("Chế độ máy yếu (bỏ qua Ollama)").text_size(13.0).on_toggle(|v| Msg::Ac(Ac::LowSpec(v))),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        row![
            column![
                text("Slot Model Mạnh (Thiết kế / Tạo bài)").size(12.0).color(pl.muted),
                styled_pick(slot_opts.clone(), strong_sel, |o: Opt| Msg::Ac(Ac::SlotStrong(o.id))),
            ]
            .spacing(4)
            .width(Length::FillPortion(1)),
            column![
                text("Slot Model Nhanh/Rẻ (Chính tả / Sửa ngắn)").size(12.0).color(pl.muted),
                styled_pick(slot_opts, fast_sel, |o: Opt| Msg::Ac(Ac::SlotFast(o.id))),
            ]
            .spacing(4)
            .width(Length::FillPortion(1)),
        ]
        .spacing(10),
        row![
            text("Hỏi xác nhận khi ước tính vượt:").size(13.0).color(pl.muted),
            text_input("8000", &thr_val)
                .on_input(|s| Msg::Ac(Ac::ConfirmThreshold(s)))
                .padding([6, 10])
                .size(13.0)
                .width(96)
                .style(input),
            text("token (mặc định 8,000)").size(12.5).color(pl.muted2),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);
    container(col).padding([14, 16]).width(Length::Fill).style(panel(pl.surface2, 14.0, Some(pl.line))).into()
}

fn item<'a>(a: &'a App, x: &'a Value) -> Element<'a, Msg> {
    let pl = pal();
    let c = &a.ai.conn;
    let id = x["id"].as_str().unwrap_or("").to_string();
    let p = x["provider"].as_str().unwrap_or("").to_string();
    let (name, desc) = who(&p);
    let s = &x["status"];
    let on = s["loggedIn"].as_bool().unwrap_or(false);
    let pending = s["pending"].as_bool().unwrap_or(false);
    let missing = s["missing"].as_bool().unwrap_or(false);
    let key_only = x["keyOnly"].as_bool().unwrap_or(false);
    let needs_key = x["needsKey"].as_bool().unwrap_or(key_only);
    let cur_base = x["baseUrl"].as_str().unwrap_or("");
    let def_base = x["defaultBaseUrl"].as_str().unwrap_or("");
    let login = c.logins.get(&id);
    let busy = login.is_some_and(|l| l["running"].as_bool().unwrap_or(false));
    let inst = c.installs.get(&p);
    let chk = c.checks.get(&id).filter(|_| on);
    let bad = chk.is_some_and(|k| k.error.is_some());
    let detail = s["detail"].as_str().unwrap_or("");
    let st = match chk {
        Some(k) if k.running => "Đang thử hỏi AI…".to_string(),
        Some(k) if k.ms.is_some() => format!("{detail} · trả lời sau {} giây", (k.ms.unwrap() as f64 / 1000.0).round().max(1.0)),
        _ if on || pending => detail.to_string(),
        _ => desc.to_string(),
    };
    let dot = container(Space::new()).width(10).height(10).style(panel(if bad { rgb(0xd97706) } else if on { pl.ok } else { pl.line2 }, 5.0, None));
    let mut head = row![dot, column![text(x["label"].as_str().unwrap_or("").to_string()).size(15.5).font(SEMI).color(pl.ink), text(st).size(13.5).color(pl.muted)].width(Length::Fill)].spacing(12).align_y(Alignment::Center);
    if on && !busy && !chk.is_some_and(|k| k.running) { head = head.push(link(if bad { "Thử lại" } else { "Kiểm tra" }, false, Msg::Ac(Ac::Check(id.clone())))) }
    let act: Option<Element<Msg>> = if busy { None }
        else if on { Some(if id == a.ai.account { text("Đang dùng").size(14).font(SEMI).color(pl.ok).into() } else { b("Dùng", false, Some(Msg::Ac(Ac::Use(id.clone())))) }) }
        else if key_only { (!c.key_open.contains(&id)).then(|| b("Kết nối", true, Some(Msg::Ac(Ac::ShowKey(id.clone()))))) }
        else if missing { if inst.is_some_and(|i| i["running"].as_bool().unwrap_or(false)) { Some(text("Đang cài…").size(14).color(pl.muted).into()) } else if c.can_install { Some(b("Cài đặt", true, Some(Msg::Ac(Ac::Install(p.clone()))))) } else { None } }
        else { Some(b("Kết nối", true, Some(Msg::Ac(Ac::Login(id.clone()))))) };
    if let Some(e) = act { head = head.push(e) }
    let mut col = column![head].spacing(10);
    if let Some(e) = chk.and_then(|k| k.error.as_deref()) { col = col.push(err(e)) }
    // đăng nhập CLI đang chạy
    if let Some(l) = login {
        let step: Element<Msg> = if l["error"].is_string() && !busy { err(l["error"].as_str().unwrap_or("")) }
            else if let Some(url) = l["url"].as_str() {
                let mut st = column![row![text("1. ").size(14).color(pl.ink), button(text(format!("Mở trang đăng nhập {name}")).size(14).font(SEMI).color(pl.blue)).padding(0).style(|_, _| button::Style::default()).on_press(Msg::OpenUrl(url.to_string()))]].spacing(8);
                if let Some(code) = l["code"].as_str() { st = st.push(row![text("2. Nhập mã này: ").size(14).color(pl.ink), container(text(code.to_string()).size(19).font(BOLD).color(pl.ink)).padding([2, 6]).style(panel(pl.hov, 5.0, None))].align_y(Alignment::Center)) }
                if p == "claude" {
                    st = st.push(text("2. Trang đưa mã thì dán vào đây:").size(14).color(pl.ink));
                    st = st.push(row![field("", c.codes.get(&id).map(|s| s.as_str()).unwrap_or(""), false, { let id = id.clone(); move |v| Msg::Ac(Ac::CodeInput(id.clone(), v)) }, Msg::Ac(Ac::CodeSubmit(id.clone()))), b("Gửi mã", false, Some(Msg::Ac(Ac::CodeSubmit(id.clone()))))].spacing(8).align_y(Alignment::Center));
                }
                st = st.push(row![text("Đang chờ bạn đăng nhập… ").size(14).color(pl.muted), link("Huỷ", false, Msg::Ac(Ac::Cancel(id.clone())))].align_y(Alignment::Center));
                st.into()
            } else { text("Đang mở trang đăng nhập…").size(14).color(pl.muted).into() };
        col = col.push(container(step).padding(iced::Padding { left: 22.0, ..Default::default() }));
    }
    // cấu hình REST API (Gemini / OpenAI-compatible / Ollama / Claude API)
    if key_only && c.key_open.contains(&id) && !on {
        let mut form = Column::new().spacing(8);
        if let Some(url) = x["keyUrl"].as_str() {
            form = form.push(row![
                text("1. ").size(14).color(pl.ink),
                button(text(key_link_label(&p)).size(14).font(SEMI).color(pl.blue)).padding(0).style(|_, _| button::Style::default()).on_press(Msg::OpenUrl(url.to_string())),
            ]);
        }
        if p == "openai" || p == "ollama" {
            let ph_url = if p == "ollama" { "http://localhost:11434/v1 (LM Studio: :1234/v1)" } else { "https://api.openai.com/v1 (OpenRouter / DeepSeek…)" };
            let url_val = c.bases.get(&id).map(|s| s.as_str()).unwrap_or(if cur_base.is_empty() { def_base } else { cur_base });
            form = form.push(text("Base URL:").size(13.5).color(pl.muted));
            form = form.push(field(ph_url, url_val, false, { let id = id.clone(); move |v| Msg::Ac(Ac::BaseInput(id.clone(), v)) }, Msg::Ac(Ac::ApiSave(id.clone()))));
        }
        if p == "ollama" {
            let mv = c.model_in.get(&id).map(|s| s.as_str()).unwrap_or("");
            form = form.push(text("Mô hình (tuỳ chọn, mặc định qwen2.5:7b):").size(13.5).color(pl.muted));
            form = form.push(row![
                field("vd: qwen2.5:7b, llama3.2, gemma3", mv, false, { let id = id.clone(); move |v| Msg::Ac(Ac::ModelInput(id.clone(), v)) }, Msg::Ac(Ac::ApiSave(id.clone()))),
                b("Kết nối", true, Some(Msg::Ac(Ac::ApiSave(id.clone())))),
            ].spacing(8).align_y(Alignment::Center));
            form = form.push(text("Mẹo: đảm bảo Ollama hoặc LM Studio đang chạy trước khi bấm Kiểm tra.").size(12).color(pl.muted2));
        } else {
            let step_txt = if needs_key { "2. Dán khoá API vào đây:" } else { "Khoá API (tuỳ chọn):" };
            let ph_key = if p == "openai" { "sk-... (bỏ trống nếu dùng server cục bộ)" } else { "Dán khoá API" };
            let submit = if p == "openai" { Msg::Ac(Ac::ApiSave(id.clone())) } else { Msg::Ac(Ac::KeySubmit(id.clone())) };
            form = form.push(text(step_txt).size(14).color(pl.ink));
            form = form.push(row![
                field(ph_key, c.keys.get(&id).map(|s| s.as_str()).unwrap_or(""), true, { let id = id.clone(); move |v| Msg::Ac(Ac::KeyInput(id.clone(), v)) }, submit.clone()),
                b("Kết nối", true, Some(submit)),
            ].spacing(8).align_y(Alignment::Center));
        }
        col = col.push(container(form).padding(iced::Padding { left: 22.0, ..Default::default() }));
    }
    // thiếu CLI
    if missing && !inst.is_some_and(|i| i["running"].as_bool().unwrap_or(false)) {
        let cmd = s["install"].as_str().unwrap_or("").to_string();
        let msg = if c.can_install { format!("Cần cài thêm công cụ của {name} (chỉ làm một lần). Hoặc tự cài bằng lệnh:") } else { format!("Máy chủ chưa có công cụ của {name}. Nhờ chủ máy chạy lệnh:") };
        col = col.push(container(column![text(msg).size(14).color(pl.ink), container(text(cmd).size(12.5).font(iced::Font::MONOSPACE).color(pl.ink)).padding([2, 6]).style(panel(pl.hov, 5.0, None))].spacing(6)).padding(iced::Padding { left: 22.0, ..Default::default() }));
    }
    if let Some(e) = inst.and_then(|i| i["error"].as_str()).filter(|_| !inst.is_some_and(|i| i["running"].as_bool().unwrap_or(false))) { col = col.push(err(e)) }
    if let Some(e) = c.errs.get(&id) { col = col.push(err(e)) }
    // mô hình mặc định
    if on {
        let list = c.models.get(&id).cloned().unwrap_or_default();
        let model = x["model"].as_str().unwrap_or("").to_string();
        let mut opts = vec![Opt { id: String::new(), label: format!("Mặc định ({})", def_model(&p)) }];
        opts.extend(list.iter().map(|(i, n)| Opt { id: i.clone(), label: n.clone() }));
        if !model.is_empty() && !list.iter().any(|(i, _)| *i == model) { opts.push(Opt { id: model.clone(), label: model.clone() }) }
        opts.push(Opt { id: "__custom".into(), label: "Tự nhập tên mô hình…".into() });
        let sel = if c.custom.contains(&id) { opts.last().cloned() } else { opts.iter().find(|o| o.id == model).cloned() };
        let idc = id.clone();
        let mut r = row![text("Mô hình mặc định").size(13.5).color(pl.muted), styled_pick(opts, sel, move |o: Opt| Msg::Ac(Ac::Model(idc.clone(), o.id)))].spacing(8).align_y(Alignment::Center);
        if c.custom.contains(&id) {
            r = r.push(field("vd: gpt-4.1, qwen2.5:14b, claude-opus-4", c.model_in.get(&id).map(|s| s.as_str()).unwrap_or(""), false, { let id = id.clone(); move |v| Msg::Ac(Ac::ModelInput(id.clone(), v)) }, Msg::Ac(Ac::ModelSubmit(id.clone()))));
            r = r.push(b("Lưu", false, Some(Msg::Ac(Ac::ModelSubmit(id.clone())))));
        }
        col = col.push(r.wrap());
    }
    // nâng cao
    let open = c.more.contains(&id);
    let mut more = column![button(text(if open { "▾ Nâng cao" } else { "▸ Nâng cao" }).size(13.5).color(pl.muted)).padding([4, 0]).style(|_, _| button::Style::default()).on_press(Msg::Ac(Ac::More(id.clone())))].spacing(6);
    if open {
        if matches!(p.as_str(), "openai" | "ollama" | "anthropic") {
            let bv = c.bases.get(&id).map(|s| s.as_str()).unwrap_or(if cur_base.is_empty() { def_base } else { cur_base });
            more = more.push(row![
                text("URL").size(12.5).color(pl.muted),
                field(def_base, bv, false, { let id = id.clone(); move |v| Msg::Ac(Ac::BaseInput(id.clone(), v)) }, Msg::Ac(Ac::ApiSave(id.clone()))),
                b("Lưu", false, Some(Msg::Ac(Ac::ApiSave(id.clone())))),
            ].spacing(8).align_y(Alignment::Center));
        }
        if !(key_only && !on) {
            let has_key = x["hasKey"].as_bool().unwrap_or(false);
            let mut r = Row::new().spacing(8).align_y(Alignment::Center);
            r = r.push(field(if has_key { "Đang dùng khoá API, dán khoá mới để đổi" } else { "Dùng khoá API thay cho đăng nhập" }, c.keys.get(&id).map(|s| s.as_str()).unwrap_or(""), true, { let id = id.clone(); move |v| Msg::Ac(Ac::KeyInput(id.clone(), v)) }, Msg::Ac(Ac::KeySubmit(id.clone()))));
            r = r.push(b("Lưu", false, Some(Msg::Ac(Ac::KeySubmit(id.clone())))));
            if has_key || p == "ollama" { r = r.push(link(if p == "ollama" { "Ngắt kết nối" } else { "Bỏ khoá" }, false, Msg::Ac(Ac::NoKey(id.clone())))) }
            more = more.push(r);
        }
        let removable = x["removable"].as_bool().unwrap_or(false);
        let mut r = row![link(format!("Thêm tài khoản {name} khác"), false, Msg::Ac(Ac::Add(p.clone())))].spacing(8);
        if removable && on && !x["hasKey"].as_bool().unwrap_or(false) && !key_only { r = r.push(link("Đăng xuất", false, Msg::Ac(Ac::Logout(id.clone())))) }
        if removable { r = r.push(link(if c.remove_sure.as_deref() == Some(id.as_str()) { "Bấm lần nữa để xoá" } else { "Xoá" }, true, Msg::Ac(Ac::Remove(id.clone())))) }
        more = more.push(r);
    }
    col = col.push(container(more).padding(iced::Padding { left: 22.0, ..Default::default() }));
    container(col).padding([14, 16]).width(Length::Fill).style(panel(pl.surface2, 14.0, Some(pl.line))).into()
}

/// Gamma trong hộp Tài khoản AI (gammaBox).
fn gamma_box(a: &App) -> Element<'_, Msg> {
    use crate::app::Gm;
    let pl = pal();
    let g = &a.gm;
    let dot = container(Space::new()).width(10).height(10).style(panel(if g.has_key { pl.ok } else { pl.line2 }, 5.0, None));
    let sub = if g.has_key { "Đã kết nối · chọn “Gamma” ở ô Tạo slide để dùng" } else { "Tạo bộ slide trên gamma.app bằng khoá API (gói miễn phí cũng có)" };
    let head = row![dot, column![text("Gamma").size(15.5).font(SEMI).color(pl.ink), text(sub).size(13.5).color(pl.muted)].width(Length::Fill)].spacing(12).align_y(Alignment::Center);
    let ph = if g.has_key { "Đang có khoá, dán khoá mới để đổi" } else { "Dán khoá API Gamma (gamma.app → Cài đặt → API keys)" };
    let mut key = row![field(ph, &g.key_in, true, |v| Msg::Gm(Gm::KeyInput(v)), Msg::Gm(Gm::SetKey)), b(if g.has_key { "Đổi khoá" } else { "Kết nối" }, !g.has_key, Some(Msg::Gm(Gm::SetKey)))].spacing(8).align_y(Alignment::Center);
    if g.has_key { key = key.push(link("Bỏ khoá", false, Msg::Gm(Gm::NoKey))) }
    let mut col = column![head, key].spacing(10);
    if !g.err.is_empty() { col = col.push(err(&g.err)) }
    if g.has_key {
        let p = &g.prefs;
        let sel = |label: &'static str, k: &'static str, opts: &[(&str, &'static str)], cur: String| -> Element<'_, Msg> {
            let o: Vec<Opt> = opts.iter().map(|(v, t)| Opt { id: v.to_string(), label: t.to_string() }).collect();
            let s = o.iter().find(|x| x.id == cur).cloned();
            row![text(label).size(13.5).color(pl.muted), styled_pick(o, s, move |x: Opt| Msg::Gm(Gm::Pref(k, if k == "numCards" { serde_json::json!(x.id.parse::<u32>().unwrap_or(8)) } else { serde_json::json!(x.id) })))].spacing(8).align_y(Alignment::Center).into()
        };
        let mut grid = Row::new().spacing(14).align_y(Alignment::Center);
        grid = grid.push(text("Mặc định mỗi lần tạo:").size(13.5).color(pl.muted));
        grid = grid.push(sel("Số trang", "numCards", &[("5", "5"), ("8", "8"), ("10", "10"), ("15", "15"), ("20", "20")], p.num_cards.to_string()));
        grid = grid.push(sel("Lượng chữ", "amount", &[("brief", "Ngắn gọn"), ("medium", "Vừa"), ("detailed", "Chi tiết"), ("extensive", "Rất chi tiết")], p.amount.clone()));
        grid = grid.push(sel("Tải về", "exportAs", &[("pptx", "PowerPoint"), ("pdf", "PDF")], p.export_as.clone()));
        grid = grid.push(sel("Ảnh", "images", &[("aiGenerated", "AI vẽ"), ("webFreeToUseCommercially", "Ảnh web dùng thương mại được"), ("pictographic", "Hình minh hoạ"), ("noImages", "Không ảnh")], p.images.clone()));
        if p.images == "aiGenerated" {
            grid = grid.push(sel("Mô hình vẽ ảnh", "imageModel", &[("", "Mặc định (Gamma tự chọn)"), ("flux-2-pro", "Flux 2 Pro"), ("gpt-image-2", "GPT Image 2"), ("ideogram-v3", "Ideogram 3"), ("recraft-v4", "Recraft 4"), ("dall-e-3", "DALL·E 3")], p.image_model.clone()));
        }
        col = col.push(grid.wrap());
    }
    container(col).padding([14, 16]).width(Length::Fill).style(panel(pl.surface2, 14.0, Some(pl.line))).into()
}

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    let pl = pal();
    let c = &a.ai.conn;
    if !c.open { return None }
    let ok = a.ai.accounts.iter().any(|x| c.usable(x));
    let top = row![
        column![
            text(if ok { "Tài khoản AI" } else { "Kết nối AI để bắt đầu" }).size(21).font(BOLD).color(pl.ink),
            text(if ok { "Đổi qua lại lúc nào cũng được, cuộc trò chuyện vẫn giữ nguyên." } else { "Chọn bất kỳ AI nào: Claude, ChatGPT, Gemini, OpenAI/OpenRouter/DeepSeek, Ollama/LM Studio (offline) hoặc Claude API." }).size(14).color(pl.muted),
        ].spacing(5).width(Length::Fill),
        button(text("×").size(22).color(pl.muted)).padding([0, 10]).style(flat).on_press(Msg::Ac(Ac::Close)),
    ].spacing(16);
    let mut list = Column::new().spacing(10);
    if c.loaded || !a.ai.accounts.is_empty() { for x in &a.ai.accounts { list = list.push(item(a, x)) } }
    else { list = list.push(text("Đang kiểm tra các tài khoản trên máy…").size(14).color(pl.muted)) }
    list = list.push(router_box(a));
    list = list.push(gamma_box(a));
    let foot = container(if ok { b("Xong", true, Some(Msg::Ac(Ac::Close))) } else { link("Để sau", false, Msg::Ac(Ac::Close)) }).width(Length::Fill).align_x(Alignment::End);
    let body = column![top, list, foot].spacing(18);
    let w = (a.size.width * 0.94).min(640.0);
    let card = container(scrollable(container(body).padding(24)).height(Length::Shrink)).width(w).max_height(a.size.height * 0.92).style(pop(pl.surface, pl.line));
    Some(iced::widget::stack![
        mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill).style(fill(Color::from_rgba8(15, 23, 42, 0.5)))).on_press(Msg::Ignore),
        container(card).center(Length::Fill),
    ].into())
}

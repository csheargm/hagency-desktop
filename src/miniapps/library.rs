//! Native consumer library. Development import is a separate navigation action.
use super::catalog_worker::{Command, Outcome, Worker};
use crate::shared::navigation_bar_button::NavigationBarButtonWidgetRefExt;
use crate::theme::Snapshot as ThemeSnapshot;
use makepad_widgets::*;
use rinx_miniapp_catalog::{App, Consent, Snapshot, Status, VerifiedBundle, ARTICLE_ID, SPACE_PULSE_ID};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum LibraryAction {
    Back,
    Developer,
    Launch(VerifiedBundle, Option<String>, String),
    Article,
    SpacePulse,
}
#[derive(Default, PartialEq)]
enum Tab {
    Recent,
    #[default]
    Mine,
    Browse,
}

fn is_builtin_article(id: &str) -> bool {
    id == ARTICLE_ID || id == crate::system_apps::ARTICLE_ID
}

fn is_builtin_space_pulse(id: &str) -> bool {
    id == SPACE_PULSE_ID || id == crate::system_apps::SPACE_PULSE_ID
}

fn account_library_root(account: &str) -> PathBuf {
    let key: String = account.bytes().map(|b| format!("{b:02x}")).collect();
    crate::app_data_dir().join("miniapps/library").join(key)
}

fn translate_catalog_text_in(language: crate::i18n::Language, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let tr = |english: &str| crate::i18n::text_for(language, english).to_owned();
    match text {
        "Another Rinx window is using this app library" => {
            return tr("Another Rinx window is using this app library");
        }
        "App Hub worker stopped; reopen Mini apps" => {
            return tr("App Hub worker stopped; reopen Mini apps");
        }
        "Log in to Matrix to browse mini apps" => {
            return tr("Log in to Matrix to browse mini apps");
        }
        "Working…" => return tr("Working…"),
        "Installed on this device" => return tr("Installed on this device"),
        "This app is not offered by the verified catalog" => {
            return tr("This app is not offered by the verified catalog");
        }
        "The verified catalog could not be saved" => {
            return tr("The verified catalog could not be saved");
        }
        "This app ships with its host and cannot be installed from the Hub" => {
            return tr("This app ships with its host and cannot be installed from the Hub");
        }
        "This app requires a Hub agent profile; Rinx provides explicit Octos services" => {
            return tr("This app requires a Hub agent profile; Rinx provides explicit Octos services");
        }
        "Palpo administration mini-apps are no longer supported" => {
            return tr("Palpo administration mini-apps are no longer supported");
        }
        "Rinx does not yet support shared WebAssembly components" => {
            return tr("Rinx does not yet support shared WebAssembly components");
        }
        _ => {}
    }
    if let Some(detail) =
        text.strip_prefix("Could not refresh App Hub. Using verified local information if available. ")
    {
        return crate::i18n::format_in(
            language,
            "Could not refresh App Hub. Using verified local information if available. {detail}",
            &[("detail", detail.to_owned())],
        );
    }
    if let Some(reason) = text.strip_prefix("Withdrawn: ") {
        return crate::i18n::format_in(language, "Withdrawn: {reason}", &[("reason", reason.to_owned())]);
    }
    if let Some(rest) = text.strip_prefix("The publisher has not listed ")
        && let Some(platform) = rest.strip_suffix(" support")
    {
        return crate::i18n::format_in(
            language,
            "The publisher has not listed {platform} support",
            &[("platform", platform.to_owned())],
        );
    }
    if let Some(rest) = text.strip_prefix("Rinx does not yet provide the ")
        && let Some(capability) = rest.strip_suffix(" service")
    {
        return crate::i18n::format_in(
            language,
            "Rinx does not yet provide the {capability} service",
            &[("capability", capability.to_owned())],
        );
    }
    if let Some(rest) = text.strip_prefix("Rinx does not yet support the ")
        && let Some(feature) = rest.strip_suffix(" feature")
    {
        return crate::i18n::format_in(
            language,
            "Rinx does not yet support the {feature} feature",
            &[("feature", feature.to_owned())],
        );
    }
    if let Some(apis) = text.strip_prefix("this host does not implement required APIs: ") {
        return crate::i18n::format_in(
            language,
            "This host does not implement required APIs: {apis}",
            &[("apis", apis.to_owned())],
        );
    }
    if let Some(rest) = text.strip_prefix("app ")
        && let Some((id, method)) = rest.split_once(" needs a host implementing ")
    {
        return crate::i18n::format_in(
            language,
            "App {id} needs a host implementing {method}",
            &[("id", id.to_owned()), ("method", method.to_owned())],
        );
    }
    if let Some(hosts) = text.strip_prefix("Reach only: ") {
        return crate::i18n::format_in(
            language,
            "Reach only: {hosts}",
            &[("hosts", hosts.to_owned())],
        );
    }
    if let Some(components) = text.strip_prefix(
        "Runs shared components App Hub reviewed, with only this app's permissions: ",
    ) {
        return crate::i18n::format_in(
            language,
            "Runs shared components App Hub reviewed, with only this app's permissions: {components}",
            &[("components", components.to_owned())],
        );
    }
    if let Some(rest) = text.strip_prefix("Run an assistant for this app (")
        && let Some(tools) = rest.strip_suffix("), inside this app's own data only")
    {
        return crate::i18n::format_in(
            language,
            "Run an assistant for this app ({tools}), inside this app's own data only",
            &[("tools", tools.to_owned())],
        );
    }
    if let Some(rest) = text.strip_prefix("the catalog is ")
        && let Some(days) =
            rest.strip_suffix(" days old; installs pause until the hub is reachable again")
    {
        return crate::i18n::format_in(
            language,
            "The catalog is {days} days old; installs pause until the hub is reachable again",
            &[("days", days.to_owned())],
        );
    }
    crate::i18n::text_for(language, text).to_owned()
}

fn translate_catalog_text(text: &str) -> String {
    translate_catalog_text_in(crate::i18n::language(), text)
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.MiniAppLibrary = #(MiniAppLibrary::register_widget(vm)) {
        width: Fill height: Fill flow: Down padding: 12 spacing: 10
        header := View {width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
            back := RinxButton {width: Fit height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 10 right: 10 top: 8 bottom: 8} text: "" icon_walk: Walk{width: 20 height: 20}
                draw_icon +: {svg: crate_resource("self://resources/icons/arrow_back.svg") color: mod.widgets.RINX_INK}}
            title := Label {width: Fill height: Fit max_lines: 1 text_overflow: Ellipsis text: #(crate::i18n::tr("Mini apps")) i18n_text: "Mini apps" draw_text +: {color: mod.widgets.RINX_INK text_style.font_size: (17 * mod.widgets.RINX_TEXT_SCALE)}}
            refresh := RinxButton {width: Fit height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 10 right: 10 top: 8 bottom: 8} text: #(crate::i18n::tr("Refresh")) i18n_text: "Refresh"}
            developer := RinxButton {width: Fit height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 10 right: 10 top: 8 bottom: 8} text: #(crate::i18n::tr("Developer")) i18n_text: "Developer"}
        }
        status := Label {width: Fill height: Fit draw_text.color: mod.widgets.RINX_MUTED text: #(crate::i18n::tr("Loading App Hub…")) i18n_text: "Loading App Hub…"}
        collection := View {width: Fill height: Fill flow: Down spacing: 10
            tabs := View {width: Fill height: Fit flow: Right spacing: 6
                recent := RinxButton {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 6 right: 6 top: 8 bottom: 8} text: #(crate::i18n::tr("Recent")) i18n_text: "Recent"}
                mine := RinxButton {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 6 right: 6 top: 8 bottom: 8} text: #(crate::i18n::tr("My apps")) i18n_text: "My apps"}
                browse := RinxButton {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 6 right: 6 top: 8 bottom: 8} text: #(crate::i18n::tr("Browse")) i18n_text: "Browse"}
            }
            search := RinxInput {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT empty_text: #(crate::i18n::tr("Find mini apps")) i18n_empty_text: "Find mini apps"}
            empty := Label {visible: false width: Fill height: Fit draw_text.color: mod.widgets.RINX_MUTED}
            list := PortalList {width: Fill height: Fill
                Filler := View {width: Fill height: 16}
                App := View {width: Fill height: Fit flow: Down padding: Inset{bottom: 8}
                    card := RoundedView {
                        width: Fill height: Fit
                        draw_bg +: {
                            color: mod.widgets.RINX_SURFACE
                            border_color: mod.widgets.RINX_BORDER
                            border_size: 1
                            border_radius: theme.corner_radius
                        }
                        row := NavigationBarButton {
                            width: Fill height: Fit flow: Right spacing: 10 padding: Inset{left: 12 right: 12 top: 12 bottom: 12} align: Align{x: 0.0 y: 0.5}
                            draw_bg +: {border_radius: theme.corner_radius}
                            icon_box := View {
                                width: 40 height: 40 flow: Overlay align: Align{x: 0.5 y: 0.5}
                                article_icon := Icon {
                                    visible: false width: 26 height: 26
                                    draw_icon +: {svg: crate_resource("self://resources/icons/file.svg") color: mod.widgets.RINX_ACCENT}
                                }
                                pulse_icon := Icon {
                                    visible: false width: 26 height: 26
                                    draw_icon +: {svg: crate_resource("self://resources/icons/gauge.svg") color: mod.widgets.RINX_ACCENT}
                                }
                                app_icon := Icon {
                                    visible: false width: 26 height: 26
                                    draw_icon +: {svg: crate_resource("self://resources/icons/squares_filled.svg") color: mod.widgets.RINX_ACCENT}
                                }
                                icon := Image {visible: false width: 40 height: 40}
                            }
                            copy := View {width: Fill height: Fit flow: Down spacing: 4
                                name := Label {width: Fill height: Fit max_lines: 1 text_overflow: Ellipsis draw_text +: {color: mod.widgets.RINX_INK text_style.font_size: (14 * mod.widgets.RINX_TEXT_SCALE)}}
                                subtitle := Label {width: Fill height: Fit max_lines: 2 text_overflow: Ellipsis draw_text +: {color: mod.widgets.RINX_MUTED text_style.font_size: (11 * mod.widgets.RINX_TEXT_SCALE)}}
                            }
                            state := Label {width: Fit height: Fit max_lines: 1 draw_text +: {color: mod.widgets.RINX_MUTED text_style.font_size: (10.5 * mod.widgets.RINX_TEXT_SCALE)}}
                        }
                    }
                }
            }
        }
        details := ScrollYView {visible: false width: Fill height: Fill flow: Down spacing: 14
            description := Label {width: Fill height: Fit draw_text.color: mod.widgets.RINX_INK}
            publisher := Label {width: Fill height: Fit draw_text.color: mod.widgets.RINX_MUTED}
            permissions := Label {width: Fill height: Fit draw_text.color: mod.widgets.RINX_INK}
            account := Label {width: Fill height: Fit draw_text.color: mod.widgets.RINX_MUTED}
            room_group := View {width: Fill height: Fit flow: Down spacing: 8
                Label {width: Fill height: Fit text: #(crate::i18n::tr("Allow access to a conversation")) i18n_text: "Allow access to a conversation" draw_text.color: mod.widgets.RINX_MUTED}
                room := DropDown {width: Fill labels: [#(crate::i18n::tr("No conversation access"))] i18n_labels: ["No conversation access"]}
            }
            availability := Label {width: Fill height: Fit draw_text.color: mod.widgets.RINX_MUTED}
            actions := View {width: Fill height: Fit flow: Right spacing: 10
                primary := RinxPrimaryButton {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 10 right: 10 top: 8 bottom: 8} text: #(crate::i18n::tr("Add")) i18n_text: "Add"}
                remove := RinxButton {width: Fit height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 12 right: 12 top: 8 bottom: 8} text: #(crate::i18n::tr("Remove")) i18n_text: "Remove"}
            }
            remove_note := Label {width: Fill height: Fit text: #(crate::i18n::tr("Removing an app keeps its saved documents.")) i18n_text: "Removing an app keeps its saved documents." draw_text.color: mod.widgets.RINX_MUTED}
            remove_confirm := View {visible: false width: Fill height: Fit flow: Right spacing: 10
                cancel := RinxButton {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 10 right: 10 top: 8 bottom: 8} text: #(crate::i18n::tr("Cancel")) i18n_text: "Cancel"}
                confirm := RinxButton {width: Fill height: mod.widgets.RINX_CONTROL_HEIGHT padding: Inset{left: 10 right: 10 top: 8 bottom: 8} text: #(crate::i18n::tr("Remove app")) i18n_text: "Remove app"}
            }
        }
    }
}
#[derive(Script, Widget)]
pub struct MiniAppLibrary {
    #[deref]
    view: View,
    #[rust]
    theme: ThemeSnapshot,
    #[rust]
    status_raw: String,
    #[rust]
    room_labels: Vec<String>,
    #[rust]
    worker: Option<Worker>,
    #[rust]
    owner: Option<String>,
    #[rust]
    snapshot: Snapshot,
    #[rust]
    tab: Tab,
    #[rust]
    selected: Option<App>,
    #[rust]
    visible: Vec<String>,
    #[rust]
    rooms: Vec<String>,
    #[rust]
    room_grant: Option<String>,
    #[rust]
    query: String,
    #[rust]
    busy: bool,
    #[rust]
    job: u64,
    #[rust]
    icons: HashMap<WidgetUid, String>,
}
impl ScriptHook for MiniAppLibrary {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        self.theme = crate::theme::snapshot_for_vm(vm);
        if apply.is_script_reapply() {
            let cx = vm.cx_mut();
            let text = translate_catalog_text(&self.status_raw);
            self.view.label(cx, ids!(status)).set_text(cx, &text);
            self.view.label(cx, ids!(status)).set_visible(cx, !text.is_empty());
            if !self.room_labels.is_empty() {
                self.room_labels[0] = crate::i18n::tr("No conversation access").to_owned();
                let room = self.view.drop_down(cx, ids!(details.room_group.room));
                room.set_labels(cx, self.room_labels.clone());
                let index = self
                    .room_grant
                    .as_ref()
                    .and_then(|id| self.rooms.iter().position(|r| r == id))
                    .unwrap_or(0);
                room.set_selected_item(cx, index);
            }
        }
    }
}
impl MiniAppLibrary {
    fn status(&mut self, cx: &mut Cx, raw: &str) {
        self.status_raw = raw.to_owned();
        let translated = translate_catalog_text(raw);
        self.view.label(cx, ids!(status)).set_text(cx, &translated);
        self.view
            .label(cx, ids!(status))
            .set_visible(cx, !translated.is_empty());
    }
    fn reset_for_account(&mut self, cx: &mut Cx, owner: Option<String>) {
        self.worker = None;
        self.snapshot = Snapshot::default();
        self.selected = None;
        self.query.clear();
        self.icons.clear();
        self.rooms.clear();
        self.room_labels.clear();
        self.room_grant = None;
        self.view.text_input(cx, ids!(search)).set_text(cx, "");
        self.busy = false;
        self.job += 1;
        self.owner = owner;
        self.status(cx, "");
    }
    fn deactivate(&mut self, cx: &mut Cx) {
        self.job += 1;
        self.busy = false;
        self.worker = None;
        self.view.redraw(cx);
    }
    fn ensure_worker(&mut self) {
        if self.worker.is_none()
            && let Some(account) = &self.owner
        {
            self.worker = Some(Worker::new(account_library_root(account)));
        }
    }
    fn request(&mut self, cx: &mut Cx, command: Command) {
        if self.busy {
            return;
        }
        self.job += 1;
        match self
            .worker
            .as_ref()
            .ok_or_else(|| "Log in to Matrix to browse mini apps".to_string())
            .and_then(|w| w.request(self.job, command))
        {
            Ok(()) => {
                self.busy = true;
                self.status(cx, "Working…");
            }
            Err(e) => {
                self.worker = None;
                self.status(cx, &e);
            }
        }
        self.view.redraw(cx);
    }
    fn begin(&mut self, cx: &mut Cx) {
        let owner = crate::sliding_sync::current_user_id().map(|u| u.to_string());
        if owner != self.owner {
            self.reset_for_account(cx, owner);
        }
        self.ensure_worker();
        self.selected = None;
        self.job += 1;
        self.busy = false;
        self.request(cx, Command::Refresh);
        self.view.redraw(cx);
    }
    fn refresh(&mut self, cx: &mut Cx) {
        let owner = crate::sliding_sync::current_user_id().map(|u| u.to_string());
        if owner != self.owner {
            self.reset_for_account(cx, owner);
        }
        if self.worker.is_none() {
            // Reconnect after a transient external lock or stopped worker.
            self.busy = false;
            self.ensure_worker();
        }
        self.request(cx, Command::Refresh);
    }
    fn record_open_for(&mut self, account: &str, id: &str) {
        let Some(current) = crate::sliding_sync::current_user_id().map(|u| u.to_string()) else {
            return;
        };
        if current != account {
            return;
        }
        if self.owner.as_deref() == Some(account)
            && let Some(worker) = &self.worker
            && worker.request(0, Command::Record(id.into())).is_ok()
        {
            return;
        }
        let worker = Worker::new(account_library_root(account));
        let _ = worker.request(0, Command::Record(id.into()));
        // Dropping `worker` queues CheckIdle after Record, so recent.json is
        // saved and `.lock` is released once no other panel is open.
    }
    fn back(&mut self, cx: &mut Cx) {
        if self.selected.take().is_some() {
            self.job += 1;
            self.busy = false;
            self.room_grant = None;
            self.view
                .view(cx, ids!(details.remove_confirm))
                .set_visible(cx, false);
            self.status(cx, "");
            self.view.redraw(cx);
        } else {
            cx.action(LibraryAction::Back);
        }
    }
    fn select(&mut self, cx: &mut Cx, id: &str) {
        if self.busy {
            return;
        }
        if is_builtin_article(id) {
            if let Some(account) = self.owner.clone() {
                self.record_open_for(&account, ARTICLE_ID);
            }
            cx.action(LibraryAction::Article);
            return;
        }
        if is_builtin_space_pulse(id) {
            if let Some(account) = self.owner.clone() {
                self.record_open_for(&account, SPACE_PULSE_ID);
            }
            cx.action(LibraryAction::SpacePulse);
            return;
        }
        self.selected = self.snapshot.apps.iter().find(|a| a.id == id).cloned();
        self.rooms.clear();
        self.rooms.push(String::new());
        self.room_grant = None;
        let mut joined: Vec<_> = crate::sliding_sync::get_client()
            .map(|c| {
                c.joined_rooms()
                    .into_iter()
                    .filter(|r| !r.is_space())
                    .map(|r| {
                        let name = r
                            .cached_display_name()
                            .map(|s| s.to_string())
                            .or_else(|| r.name())
                            .unwrap_or_else(|| r.room_id().to_string());
                        (name, r.room_id().to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        joined.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        let mut labels = vec![crate::i18n::tr("No conversation access").to_owned()];
        for (name, id) in joined {
            labels.push(name);
            self.rooms.push(id);
        }
        let room = self.view.drop_down(cx, ids!(details.room_group.room));
        self.room_labels = labels.clone();
        room.set_labels(cx, labels);
        room.set_selected_item(cx, 0);
        self.view
            .view(cx, ids!(details.remove_confirm))
            .set_visible(cx, false);
        self.status(cx, "");
        self.view.redraw(cx);
    }
    fn pump(&mut self, cx: &mut Cx) {
        let owner = crate::sliding_sync::current_user_id().map(|u| u.to_string());
        if self.owner != owner {
            self.begin(cx);
            return;
        }
        let replies: Vec<_> = self
            .worker
            .as_ref()
            .map(|w| w.receive.try_iter().collect())
            .unwrap_or_default();
        for reply in replies {
            self.snapshot = reply.snapshot;
            if reply.job == self.job || (reply.job == 0 && reply.result.is_err()) {
                self.busy = false;
            }
            // Snapshot is account-owned and may update the library after Back,
            // but a superseded open can never start an app in another page.
            let current = reply.job == self.job || reply.job == 0;
            if current {
                match reply.result {
                    Ok(Outcome::Opened(bundle)) => {
                        if let Some(account) = &self.owner {
                            cx.action(LibraryAction::Launch(
                                bundle,
                                self.room_grant.clone(),
                                account.clone(),
                            ));
                        }
                    }
                    Ok(Outcome::Updated) => {
                        if reply.job == self.job || !self.busy {
                            let warning = self.snapshot.warning.clone().unwrap_or_default();
                            self.status(cx, &warning);
                        }
                    }
                    Err(e) => {
                        if reply.job == 0 {
                            self.worker = None;
                        }
                        self.status(cx, &e);
                    }
                }
            }
            if let Some(selected) = &self.selected {
                self.selected = self
                    .snapshot
                    .apps
                    .iter()
                    .find(|a| a.id == selected.id)
                    .cloned();
            }
            self.icons.clear();
            self.view.redraw(cx);
        }
    }
    fn filtered(&self) -> Vec<String> {
        let query = self.query.to_lowercase();
        let mut out = Vec::new();
        let article_haystack = format!(
            "article editor {} {}",
            crate::i18n::tr("Article editor"),
            crate::i18n::tr("Write, preview and publish articles")
        )
        .to_lowercase();
        if self.tab != Tab::Browse
            && article_haystack.contains(&query)
            && (self.tab != Tab::Recent || self.snapshot.recent.iter().any(|id| is_builtin_article(id)))
        {
            out.push(ARTICLE_ID.into());
        }
        let pulse_haystack = format!(
            "space pulse dashboard 态势 状态 看板 {} {}",
            crate::i18n::tr("Space Pulse"),
            crate::i18n::tr("Real-time Space, project and compute pool pulse.")
        )
        .to_lowercase();
        if self.tab != Tab::Browse
            && pulse_haystack.contains(&query)
            && (self.tab != Tab::Recent
                || self.snapshot.recent.iter().any(|id| is_builtin_space_pulse(id)))
        {
            out.push(SPACE_PULSE_ID.into());
        }
        for app in &self.snapshot.apps {
            if is_builtin_article(&app.id) || is_builtin_space_pulse(&app.id) {
                continue;
            }
            if self.tab != Tab::Browse && !app.installed {
                continue;
            }
            if self.tab == Tab::Recent && !self.snapshot.recent.contains(&app.id) {
                continue;
            }
            if format!("{} {} {}", app.name, app.subtitle, app.publisher)
                .to_lowercase()
                .contains(&query)
            {
                out.push(app.id.clone());
            }
        }
        if self.tab == Tab::Recent {
            out.sort_by_key(|id| {
                self.snapshot
                    .recent
                    .iter()
                    .position(|r| r == id)
                    .unwrap_or(usize::MAX)
            });
        }
        out
    }
}
impl Widget for MiniAppLibrary {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if !self.view.visible() {
            // Hidden panels (e.g. Agent tab or closed App Hub) must never start a
            // catalog worker or hold the account library `.lock`.
            let owner = crate::sliding_sync::current_user_id().map(|u| u.to_string());
            if self.owner != owner {
                self.reset_for_account(cx, owner);
            } else if self.worker.is_some() {
                self.deactivate(cx);
            }
            return;
        }
        self.pump(cx);
        if let Event::Actions(actions) = event {
            if self.view.button(cx, ids!(header.back)).clicked(actions) {
                self.back(cx);
            }
            if self
                .view
                .button(cx, ids!(header.developer))
                .clicked(actions)
            {
                cx.action(LibraryAction::Developer);
            }
            if self.view.button(cx, ids!(header.refresh)).clicked(actions) {
                self.refresh(cx);
            }
            for (path, tab) in [
                (ids!(tabs.recent), Tab::Recent),
                (ids!(tabs.mine), Tab::Mine),
                (ids!(tabs.browse), Tab::Browse),
            ] {
                if self.view.button(cx, path).clicked(actions) {
                    self.tab = tab;
                    self.view
                        .portal_list(cx, ids!(list))
                        .set_first_id_and_scroll(0, 0.0);
                    self.view.redraw(cx);
                }
            }
            if let Some(query) = self.view.text_input(cx, ids!(search)).changed(actions) {
                self.query = query;
                self.view.redraw(cx);
            }
            let list = self.view.portal_list(cx, ids!(list));
            for (index, widget) in list.items_with_actions(actions) {
                if !list.was_scrolling()
                    && widget
                        .navigation_bar_button(cx, ids!(card.row))
                        .clicked(actions)
                {
                    if let Some(id) = self.visible.get(index).cloned() {
                        self.select(cx, &id);
                    }
                }
            }
            if let Some(app) = self.selected.clone() {
                if self
                    .view
                    .button(cx, ids!(details.actions.primary))
                    .clicked(actions)
                    && !self.busy
                {
                    let consent = Consent {
                        id: app.id,
                        entry: app.consent,
                    };
                    match app.status {
                        Status::Available | Status::Update => {
                            self.request(cx, Command::Install(consent))
                        }
                        Status::Installed => {
                            let selected = self
                                .view
                                .drop_down(cx, ids!(details.room_group.room))
                                .selected_item();
                            self.room_grant = self
                                .rooms
                                .get(selected)
                                .filter(|id| !id.is_empty())
                                .cloned();
                            self.request(cx, Command::Open(consent));
                        }
                        Status::Unavailable(_) => {}
                    }
                }
                if self
                    .view
                    .button(cx, ids!(details.actions.remove))
                    .clicked(actions)
                {
                    self.view
                        .view(cx, ids!(details.remove_confirm))
                        .set_visible(cx, true);
                }
                if self
                    .view
                    .button(cx, ids!(details.remove_confirm.cancel))
                    .clicked(actions)
                {
                    self.view
                        .view(cx, ids!(details.remove_confirm))
                        .set_visible(cx, false);
                }
                if self
                    .view
                    .button(cx, ids!(details.remove_confirm.confirm))
                    .clicked(actions)
                {
                    self.request(
                        cx,
                        Command::Remove(self.selected.as_ref().unwrap().id.clone()),
                    );
                    self.view
                        .view(cx, ids!(details.remove_confirm))
                        .set_visible(cx, false);
                }
            }
        }
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let details = self.selected.is_some();
        self.view
            .view(cx, ids!(collection))
            .set_visible(cx, !details);
        self.view.view(cx, ids!(details)).set_visible(cx, details);
        self.view
            .button(cx, ids!(header.developer))
            .set_visible(cx, !details);
        for (path, tab) in [
            (ids!(tabs.recent), Tab::Recent),
            (ids!(tabs.mine), Tab::Mine),
            (ids!(tabs.browse), Tab::Browse),
        ] {
            let mut button = self.view.button(cx, path);
            let color = if self.tab == tab {
                self.theme.accent
            } else {
                self.theme.muted
            };
            script_apply_eval!(cx, button, {draw_text +: {color: #(color)}});
        }
        let title = self
            .selected
            .as_ref()
            .map(|a| a.name.as_str())
            .unwrap_or_else(|| crate::i18n::tr("Mini apps"));
        self.view.label(cx, ids!(header.title)).set_text(cx, title);
        if let Some(app) = &self.selected {
            let subtitle = translate_catalog_text(&app.subtitle);
            self.view
                .label(cx, ids!(details.description))
                .set_text(cx, &format!("{subtitle}\n\n{}", app.description));
            self.view.label(cx, ids!(details.publisher)).set_text(
                cx,
                &format!("{} · {}\n{}", app.publisher, app.version, app.repository),
            );
            let permissions_text: Vec<String> = app
                .permissions
                .iter()
                .map(|p| translate_catalog_text(p))
                .collect();
            self.view.label(cx, ids!(details.permissions)).set_text(
                cx,
                &format!(
                    "{}\n{}",
                    crate::i18n::tr("Permissions"),
                    permissions_text.join("\n")
                ),
            );
            let account = self
                .owner
                .as_deref()
                .unwrap_or_else(|| crate::i18n::tr("Not logged in"));
            self.view.label(cx, ids!(details.account)).set_text(
                cx,
                &crate::i18n::format(
                    "Open uses your current account: {account}\nAccess ends when you close the app.",
                    &[("account", account.to_owned())],
                ),
            );
            let (button, available, message) = match &app.status {
                Status::Available => (
                    crate::i18n::tr("Add"),
                    true,
                    crate::i18n::tr("Add this app with the permissions above.").to_owned(),
                ),
                Status::Update => (
                    crate::i18n::tr("Update"),
                    true,
                    crate::i18n::tr("Review the permissions above before updating.").to_owned(),
                ),
                Status::Installed => (
                    crate::i18n::tr("Open"),
                    true,
                    crate::i18n::tr("Open allows these permissions for this session.").to_owned(),
                ),
                Status::Unavailable(reason) => (
                    crate::i18n::tr("Unavailable"),
                    false,
                    translate_catalog_text(reason),
                ),
            };
            self.view
                .label(cx, ids!(details.availability))
                .set_text(cx, &message);
            self.view.button(cx, ids!(details.actions.primary)).set_text(
                cx,
                if self.busy {
                    crate::i18n::tr("Working…")
                } else {
                    button
                },
            );
            self.view
                .button(cx, ids!(details.actions.primary))
                .set_enabled(cx, available && !self.busy);
            self.view
                .button(cx, ids!(details.actions.remove))
                .set_visible(cx, app.installed);
            self.view
                .label(cx, ids!(details.remove_note))
                .set_visible(cx, app.installed);
        }
        self.visible = self.filtered();
        let empty = !details && !self.busy && self.visible.is_empty();
        self.view.label(cx, ids!(empty)).set_visible(cx, empty);
        if empty {
            let message = if !self.query.is_empty() {
                crate::i18n::tr("No matching mini apps.")
            } else if self.tab == Tab::Recent {
                crate::i18n::tr("Apps you open appear here. Choose My apps or Browse to start.")
            } else if self.snapshot.verified {
                crate::i18n::tr(
                    "No apps are published in App Hub yet. Your built-in editor is in My apps.",
                )
            } else {
                crate::i18n::tr("App Hub is not available yet. Your built-in editor is in My apps.")
            };
            self.view.label(cx, ids!(empty)).set_text(cx, message);
        }
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.borrow_mut::<PortalList>() {
                list.set_item_range(cx, 0, self.visible.len());
                while let Some(index) = list.next_visible_item(cx) {
                    let Some(id) = self.visible.get(index) else {
                        list.item(cx, index, id!(Filler)).draw_all(cx, scope);
                        continue;
                    };
                    let item = list.item(cx, index, id!(App));
                    let app = self.snapshot.apps.iter().find(|a| &a.id == id);
                    let (name, subtitle, state) = if let Some(app) = app {
                        (
                            app.name.clone(),
                            translate_catalog_text(&app.subtitle),
                            match app.status {
                                Status::Available => crate::i18n::tr("Add"),
                                Status::Installed => crate::i18n::tr("Open"),
                                Status::Update => crate::i18n::tr("Update"),
                                Status::Unavailable(_) => crate::i18n::tr("Unavailable"),
                            },
                        )
                    } else if is_builtin_space_pulse(id) {
                        (
                            crate::i18n::tr("Space Pulse").to_owned(),
                            crate::i18n::tr("Real-time Space, project and compute pool pulse.")
                                .to_owned(),
                            crate::i18n::tr("Built in"),
                        )
                    } else {
                        (
                            crate::i18n::tr("Article editor").to_owned(),
                            crate::i18n::tr("Write, preview and publish articles").to_owned(),
                            crate::i18n::tr("Built in"),
                        )
                    };
                    item.label(cx, ids!(card.row.copy.name)).set_text(cx, &name);
                    item.label(cx, ids!(card.row.copy.subtitle))
                        .set_text(cx, &subtitle);
                    item.label(cx, ids!(card.row.state)).set_text(cx, state);

                    let source = app.and_then(|a| a.icon.as_deref()).unwrap_or("");
                    let builtin_article = is_builtin_article(id);
                    let builtin_pulse = is_builtin_space_pulse(id);
                    let has_image = !source.is_empty();
                    item.widget(cx, ids!(card.row.icon_box.article_icon))
                        .set_visible(cx, builtin_article && !has_image);
                    item.widget(cx, ids!(card.row.icon_box.pulse_icon))
                        .set_visible(cx, builtin_pulse && !has_image);
                    item.widget(cx, ids!(card.row.icon_box.app_icon))
                        .set_visible(cx, !builtin_article && !builtin_pulse);
                    let image = item.image(cx, ids!(card.row.icon_box.icon));
                    image.set_visible(cx, has_image);
                    if has_image {
                        let key = format!("{id}:{source}");
                        if self.icons.get(&image.widget_uid()) != Some(&key) {
                            if source.starts_with("https://") {
                                let _ = image.load_image_http_by_url_async(cx, source);
                            } else {
                                let _ = image
                                    .load_image_file_by_path_async(cx, std::path::Path::new(source));
                            }
                            self.icons.insert(image.widget_uid(), key);
                        }
                    }
                    item.draw_all(cx, scope);
                }
            }
        }
        DrawStep::done()
    }
}
impl MiniAppLibraryRef {
    pub fn begin(&self, cx: &mut Cx) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.begin(cx);
        }
    }
    pub fn deactivate(&self, cx: &mut Cx) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.deactivate(cx);
        }
    }
    pub fn record(&self, account: &str, id: &str) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.record_open_for(account, id);
        }
    }
    pub fn back_to_list(&self, cx: &mut Cx) -> bool {
        if let Some(mut inner) = self.borrow_mut() {
            if inner.selected.is_some() {
                inner.back(cx);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library_with_text_scale(text_scale: f64) -> (Cx, MiniAppLibrary) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let panel = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::i18n::install(vm);
            makepad_code_editor::script_mod(vm);
            crate::shared::script_mod(vm);
            if (text_scale - 1.0).abs() > f64::EPSILON {
                let control_height = 44.0_f64.max(24.0 * text_scale + 20.0);
                script_eval!(vm, {
                    mod.widgets.RINX_TEXT_SCALE = #(text_scale)
                    mod.widgets.RINX_BODY_SIZE = #(11.0 * text_scale)
                    mod.widgets.RINX_META_SIZE = #(9.5 * text_scale)
                    mod.widgets.RINX_TITLE_SIZE = #(17.0 * text_scale)
                    mod.widgets.RINX_CONTROL_HEIGHT = #(control_height)
                });
            }
            vm.bx.captured_errors = Some(Vec::new());
            super::script_mod(vm);
            let value =
                vm.eval(script! {use mod.prelude.widgets.* use mod.widgets.* MiniAppLibrary{}});
            let panel = MiniAppLibrary::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(
                errors.is_empty(),
                "Mini-app library script errors: {errors:?}"
            );
            panel
        });
        (cx, panel)
    }

    fn library() -> (Cx, MiniAppLibrary) {
        library_with_text_scale(1.0)
    }

    fn draw_panel(cx: &mut Cx, panel: &mut MiniAppLibrary, width: f64, height: f64) {
        use makepad_widgets::makepad_draw::cx_draw::CxDraw;
        let pass = DrawPass::new(cx);
        pass.set_size(cx, dvec2(width, height));
        let mut list = DrawList2d::new(cx);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(cx, &event);
        let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass, None);
        list.begin_always(&mut cx2d);
        cx2d.begin_root_turtle(dvec2(width, height), Layout::flow_overlay());
        panel.draw_all(&mut cx2d, &mut Scope::empty());
        cx2d.end_pass_sized_turtle();
        list.end(&mut cx2d);
        cx2d.end_pass(&pass);
    }

    fn app(id: &str, installed: bool) -> App {
        App {
            id: id.into(),
            name: id.into(),
            version: "1".into(),
            subtitle: "Short description that may wrap on a narrow side column".into(),
            description: "Detailed app description.".into(),
            publisher: "Test publisher".into(),
            repository: "https://example.invalid/app".into(),
            permissions: vec!["Read your profile".into()],
            icon: None,
            status: if installed {
                Status::Installed
            } else {
                Status::Available
            },
            installed,
            consent: "test".into(),
        }
    }

    #[test]
    fn native_library_filters_installed_recent_and_catalog_apps() {
        let (_cx, mut panel) = library();
        panel.snapshot.apps = vec![app("counter", true), app("weather", false)];
        panel.snapshot.recent = vec!["counter".into(), SPACE_PULSE_ID.into(), ARTICLE_ID.into()];
        assert_eq!(panel.filtered(), [ARTICLE_ID, SPACE_PULSE_ID, "counter"]);
        panel.tab = Tab::Recent;
        assert_eq!(panel.filtered(), ["counter", SPACE_PULSE_ID, ARTICLE_ID]);
        panel.tab = Tab::Browse;
        assert_eq!(panel.filtered(), ["counter", "weather"]);
        panel.query = "WEATHER".into();
        assert_eq!(panel.filtered(), ["weather"]);
    }

    #[test]
    fn builtin_space_pulse_shows_in_mine_and_recent_with_search_and_pulse_icon() {
        assert!(is_builtin_space_pulse(SPACE_PULSE_ID));
        assert!(is_builtin_space_pulse(crate::system_apps::SPACE_PULSE_ID));
        assert!(!is_builtin_space_pulse("org.example.other"));

        let (mut cx, mut panel) = library();
        for query in ["space", "pulse", "态势", "状态", "看板"] {
            panel.tab = Tab::Mine;
            panel.query = query.into();
            assert_eq!(
                panel.filtered(),
                [SPACE_PULSE_ID],
                "query {query:?} must match built-in Space Pulse"
            );
        }
        panel.query.clear();
        panel.tab = Tab::Mine;
        draw_panel(&mut cx, &mut panel, 360.0, 760.0);
        let list = panel.view.portal_list(&mut cx, ids!(list));
        let item = list.item(&mut cx, 1, id!(App));
        assert!(item.widget(&mut cx, ids!(card.row.icon_box.pulse_icon)).visible());
        assert!(!item.widget(&mut cx, ids!(card.row.icon_box.article_icon)).visible());
        assert!(!item.widget(&mut cx, ids!(card.row.icon_box.app_icon)).visible());
        assert_eq!(
            item.label(&mut cx, ids!(card.row.copy.name)).text(),
            crate::i18n::tr("Space Pulse")
        );
        assert_eq!(
            item.label(&mut cx, ids!(card.row.state)).text(),
            crate::i18n::tr("Built in")
        );

        MiniAppLibrary::select(&mut panel, &mut cx, SPACE_PULSE_ID);
        assert!(
            cx.new_actions
                .iter()
                .any(|action| matches!(action.downcast_ref::<LibraryAction>(), Some(LibraryAction::SpacePulse))),
            "selecting built-in Space Pulse must emit LibraryAction::SpacePulse"
        );

        // Catalog client retains SPACE_PULSE_ID in recent history and refuses removal.
        let dir = tempfile::tempdir().unwrap();
        let hub_dir = dir.path().join("hub");
        std::fs::create_dir_all(&hub_dir).unwrap();
        let anchor = rinx_miniapp_catalog::hub::HubKey::generate().public_hex();
        let mut client = rinx_miniapp_catalog::Client::new(
            dir.path().join("lib"),
            rinx_miniapp_catalog::Source::Directory(hub_dir),
            anchor,
            "macos",
        )
        .unwrap();
        let snap = client.record_open(SPACE_PULSE_ID).unwrap();
        assert!(snap.recent.contains(&SPACE_PULSE_ID.to_string()));
        assert!(client.remove(SPACE_PULSE_ID).is_err());
    }

    #[test]
    fn builtin_article_id_matches_both_catalog_and_system_app_ids() {
        assert!(is_builtin_article(ARTICLE_ID));
        assert!(is_builtin_article(crate::system_apps::ARTICLE_ID));
        assert!(!is_builtin_article("org.example.other"));

        let (mut cx, mut panel) = library();
        draw_panel(&mut cx, &mut panel, 360.0, 760.0);
        let list = panel.view.portal_list(&mut cx, ids!(list));
        let item = list.item(&mut cx, 0, id!(App));
        assert!(item.widget(&mut cx, ids!(card.row.icon_box.article_icon)).visible());
        assert!(!item.widget(&mut cx, ids!(card.row.icon_box.app_icon)).visible());
        assert!(!item.widget(&mut cx, ids!(card.row.icon_box.icon)).visible());
    }

    #[test]
    fn hidden_library_never_starts_worker_or_grabs_lock() {
        let (mut cx, mut panel) = library();
        panel.view.set_visible(&mut cx, false);
        panel.owner = Some("@stale:example.org".into());
        panel.handle_event(&mut cx, &Event::Startup, &mut Scope::empty());
        assert!(panel.worker.is_none(), "hidden panel must never spawn a catalog worker");
        assert!(!panel.busy);
    }

    #[test]
    fn record_open_for_refuses_to_write_without_matching_current_account() {
        let (_cx, mut panel) = library();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("other-account");
        let source = dir.path().join("hub");
        std::fs::create_dir_all(&source).unwrap();
        let anchor = rinx_miniapp_catalog::hub::HubKey::generate().public_hex();
        panel.owner = Some("@other:example.org".into());
        panel.worker = Some(Worker::connect(root.clone(), move |r, platform| {
            rinx_miniapp_catalog::Client::new(
                r,
                rinx_miniapp_catalog::Source::Directory(source),
                anchor,
                platform,
            )
        }));
        let _ = panel
            .worker
            .as_ref()
            .unwrap()
            .receive
            .recv_timeout(std::time::Duration::from_secs(5));
        // No matching Matrix session is active, so record_open_for must not write into
        // `other-account`'s library even though `panel.worker` is attached to it.
        panel.record_open_for("@other:example.org", ARTICLE_ID);
        drop(panel.worker.take());
        assert!(!root.join("recent.json").exists());
    }

    #[test]
    fn catalog_messages_translate_cleanly_in_chinese() {
        let zh = crate::i18n::Language::Chinese;
        assert_eq!(
            translate_catalog_text_in(zh, "Another Rinx window is using this app library"),
            "另一个 Rinx 窗口正在使用此应用库"
        );
        assert_eq!(
            translate_catalog_text_in(zh, "Withdrawn: Policy violation"),
            "已撤回：Policy violation"
        );
        assert_eq!(
            translate_catalog_text_in(
                zh,
                "the catalog is 70 days old; installs pause until the hub is reachable again"
            ),
            "当前目录已过期 70 天；在重新连接应用中心前暂不支持安装"
        );
        assert_eq!(
            crate::i18n::text_for(zh, "Mini apps"),
            "小应用"
        );
        assert_eq!(
            crate::i18n::text_for(zh, "Article editor"),
            "文章编辑器"
        );
        assert_eq!(
            crate::i18n::text_for(zh, "Write, preview and publish articles"),
            "撰写、预览并发布文章"
        );
        assert_eq!(
            crate::i18n::text_for(zh, "Built in"),
            "内置"
        );
        assert_eq!(
            translate_catalog_text_in(zh, "Rinx does not yet support the wasm-components-v1 feature"),
            "Rinx 暂不支持 wasm-components-v1 特性"
        );
        assert_eq!(
            translate_catalog_text_in(zh, "Rinx does not yet support shared WebAssembly components"),
            "Rinx 暂不支持共享 WebAssembly 组件"
        );
        assert_eq!(
            translate_catalog_text_in(zh, "Reach only: api.open-meteo.com"),
            "仅可访问网络主机：api.open-meteo.com"
        );
        assert_eq!(
            translate_catalog_text_in(zh, "Draw its screens, and nothing else"),
            "仅绘制自身界面，无其他权限"
        );
        assert_eq!(
            translate_catalog_text_in(zh, "Keep its own data on this device"),
            "在此设备上保存应用自身数据"
        );
    }

    #[test]
    fn back_from_details_cancels_pending_launch_and_returns_to_library() {
        let (mut cx, mut panel) = library();
        panel.selected = Some(app("counter", true));
        panel.busy = true;
        panel.job = 5;
        panel.room_grant = Some("!private:example.org".into());
        panel.back(&mut cx);
        assert!(panel.selected.is_none());
        assert!(panel.room_grant.is_none());
        assert!(!panel.busy);
        assert_eq!(panel.job, 6);
        assert!(
            cx.new_actions.is_empty(),
            "Back from details must not close the outer mini-app modal"
        );
    }

    #[test]
    fn native_layout_fits_narrow_large_text_and_desktop_widths_without_clipping() {
        for text_scale in [1.0, 1.35] {
            for (width, details, empty) in [
                (320.0, false, false),
                (360.0, false, false),
                (360.0, true, false),
                (360.0, false, true),
                (1024.0, false, false),
                (1024.0, true, false),
                (1024.0, false, true),
            ] {
                let (mut cx, mut panel) = library_with_text_scale(text_scale);
                panel.snapshot.apps = vec![app("counter", true)];
                if details {
                    panel.selected = Some(app("counter", true));
                }
                if empty {
                    panel.snapshot.apps.clear();
                    panel.tab = Tab::Browse;
                }
                draw_panel(&mut cx, &mut panel, width, 760.0);
                let paths: [&[LiveId]; 4] = if details {
                    [
                        ids!(header.back),
                        ids!(details.actions.primary),
                        ids!(details.actions.remove),
                        ids!(details.room_group.room),
                    ]
                } else {
                    [
                        ids!(header.back),
                        ids!(header.developer),
                        ids!(tabs.browse),
                        ids!(list),
                    ]
                };
                for path in paths {
                    let rect = panel.view.widget(&mut cx, path).area().rect(&cx);
                    assert!(
                        rect.size.x > 0.0
                            && rect.pos.x >= 0.0
                            && rect.pos.x + rect.size.x <= width + 0.5,
                        "widget {path:?} exceeds {width} (text_scale={text_scale}): {rect:?}",
                    );
                }
                if !details && !empty {
                    let header_rect = panel.view.widget(&mut cx, ids!(header)).area().rect(&cx);
                    let refresh_rect = panel.view.widget(&mut cx, ids!(header.refresh)).area().rect(&cx);
                    assert!(
                        header_rect.size.y + 0.5 >= refresh_rect.size.y,
                        "header {header_rect:?} clips refresh button {refresh_rect:?}"
                    );
                    let list = panel.view.portal_list(&mut cx, ids!(list));
                    let item = list.item(&mut cx, 0, id!(App));
                    let card_rect = item.widget(&mut cx, ids!(card)).area().rect(&cx);
                    let name_rect = item.widget(&mut cx, ids!(card.row.copy.name)).area().rect(&cx);
                    let sub_rect = item.widget(&mut cx, ids!(card.row.copy.subtitle)).area().rect(&cx);
                    assert!(
                        sub_rect.pos.y + sub_rect.size.y <= card_rect.pos.y + card_rect.size.y + 0.5,
                        "subtitle {sub_rect:?} clipped by card {card_rect:?} (name={name_rect:?}, width={width}, text_scale={text_scale})",
                    );
                }
            }
        }
    }
}

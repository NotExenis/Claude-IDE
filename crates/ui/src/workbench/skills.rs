//! The skills library screen and syncing skills into each account.
use super::{Screen, Workbench};
use crate::bridge;
use crate::widgets::{self, chip};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::*;
use skills::{Skill, Source};
use std::collections::HashSet;
use std::path::PathBuf;

impl Workbench {
    /// Bundled skills plus the user's imported ones (an import can never shadow a bundled name).
    pub(crate) fn load_skill_library(library_dir: &std::path::Path) -> Vec<Skill> {
        let mut all = skills::bundled();
        let taken: HashSet<String> = all.iter().map(|s| s.name.clone()).collect();
        all.extend(
            skills::load_library(library_dir)
                .into_iter()
                .filter(|s| !taken.contains(&s.name)),
        );
        all
    }

    /// Git URL of each imported skill that remembers one.
    pub(crate) fn load_skill_sources(
        library: &[Skill],
        library_dir: &std::path::Path,
    ) -> std::collections::HashMap<String, String> {
        library
            .iter()
            .filter(|s| s.source == Source::Imported)
            .filter_map(|s| skills::read_source(library_dir, &s.name).map(|u| (s.name.clone(), u)))
            .collect()
    }

    pub(crate) fn reload_library(&mut self) {
        self.library = Self::load_skill_library(&self.library_dir);
        self.skill_sources = Self::load_skill_sources(&self.library, &self.library_dir);
    }

    /// Shows the Skills page and works out which skills fit the open project.
    pub(crate) fn open_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = Screen::Skills;
        let names: Option<Vec<String>> = match (&self.workspace, &self.remote) {
            (Some(_), Some(_)) => Some(
                self.tree
                    .values()
                    .flatten()
                    .filter(|e| !e.is_dir)
                    .map(|e| e.name.clone())
                    .collect(),
            ),
            _ => None,
        };
        match (names, self.workspace.clone()) {
            (Some(names), _) => {
                self.skill_suggestions = skills::suggest(names.iter().map(String::as_str));
            }
            (None, Some(root)) => {
                cx.spawn_in(window, async move |this, cx| {
                    let found = bridge::run(async move {
                        tokio::task::spawn_blocking(move || {
                            let names = crate::workspace::collect_file_names(&root, 4000);
                            skills::suggest(names.iter().map(String::as_str))
                        })
                        .await
                        .unwrap_or_default()
                    })
                    .await
                    .unwrap_or_default();
                    this.update(cx, |this, cx| {
                        this.skill_suggestions = found;
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            (None, None) => self.skill_suggestions.clear(),
        }
        cx.notify();
    }

    /// Turns a skill on for every account (the suggestion card's button).
    pub(crate) fn enable_everywhere(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<i64> = self.accounts.iter().map(|r| r.account.id).collect();
        for id in ids {
            if !self.skill_enabled(id, name) {
                let _ = self.db.set_skill_enabled(id, name, true);
                if let Some(off) = self.skills_off.get_mut(&id) {
                    off.remove(name);
                }
            }
        }
        self.sync_all_skills(window, cx);
        cx.notify();
    }

    /// Clones the git URL in the input and lists the skills found in it.
    pub(crate) fn fetch_from_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.git_input.read(cx).value().trim().to_string();
        if let Err(e) = skills::validate_git_url(&url) {
            self.skills_notice = e;
            cx.notify();
            return;
        }
        self.start_git_fetch(url, None, window, cx);
    }

    /// `update_name`: when set, the fetch is an update of that installed skill.
    fn start_git_fetch(
        &mut self,
        url: String,
        update_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.git_busy {
            return;
        }
        self.git_busy = true;
        self.skills_notice = "Fetching…".into();
        self.git_found.clear();
        cx.notify();
        let work = self.root.join("tmp-git");
        let u = url.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move {
                tokio::task::spawn_blocking(move || skills::fetch_skills(&u, &work))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
            })
            .await
            .and_then(|r| r);
            this.update(cx, |this, cx| {
                this.git_busy = false;
                this.skills_notice.clear();
                match (res, update_name) {
                    (Err(e), _) => this.skills_notice = format!("Could not fetch: {e}"),
                    (Ok(found), None) => {
                        this.git_found_url = url;
                        this.git_found = found;
                    }
                    (Ok(found), Some(name)) => match found.into_iter().find(|s| s.name == name) {
                        None => {
                            this.skills_notice =
                                format!("“{name}” is no longer in that repository.")
                        }
                        Some(s) if this.library.iter().any(|l| l.content == s.content) => {
                            this.skills_notice = format!("“{name}” is already up to date.")
                        }
                        Some(s) => {
                            this.import_candidate = Some(s);
                            this.import_source = Some(url);
                            this.import_replaces = true;
                        }
                    },
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reviews one skill found in the fetched repository.
    pub(crate) fn review_found(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(skill) = self.git_found.get(i).cloned() else {
            return;
        };
        if self.library.iter().any(|s| s.name == skill.name) {
            self.skills_notice = format!(
                "A skill named “{}” already exists. Remove it first, or use its Update button.",
                skill.name
            );
        } else {
            self.skills_notice.clear();
            self.import_candidate = Some(skill);
            self.import_source = Some(self.git_found_url.clone());
            self.import_replaces = false;
        }
        cx.notify();
    }

    /// Re-fetches an imported skill from where it came from.
    pub(crate) fn update_skill(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self.skill_sources.get(&name).cloned() else {
            return;
        };
        self.start_git_fetch(url, Some(name), window, cx);
    }

    pub(crate) fn skill_enabled(&self, account_id: i64, name: &str) -> bool {
        !self
            .skills_off
            .get(&account_id)
            .is_some_and(|off| off.contains(name))
    }

    pub(crate) fn toggle_skill(
        &mut self,
        account_id: i64,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enable = !self.skill_enabled(account_id, &name);
        let _ = self.db.set_skill_enabled(account_id, &name, enable);
        let off = self.skills_off.entry(account_id).or_default();
        if enable {
            off.remove(&name);
        } else {
            off.insert(name);
        }
        self.sync_skills(account_id, window, cx);
        cx.notify();
    }

    /// Makes one account's skills folder match what is enabled for it.
    pub(crate) fn sync_skills(
        &mut self,
        account_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.accounts.iter().find(|r| r.account.id == account_id) else {
            return;
        };
        if row.account.provider != store::Provider::Claude {
            return; // skills reach other providers by inlining them into the prompt
        }
        let dir = PathBuf::from(&row.account.dir);
        let name = row.account.name.clone();
        let wanted: Vec<Skill> = self
            .library
            .iter()
            .filter(|s| self.skill_enabled(account_id, &s.name))
            .cloned()
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move {
                tokio::task::spawn_blocking(move || {
                    let refs: Vec<&Skill> = wanted.iter().collect();
                    skills::sync_account(&dir, &refs).map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
            })
            .await
            .and_then(|r| r);
            this.update(cx, |this, cx| {
                match res {
                    Ok(report) if !report.skipped.is_empty() => {
                        let list: Vec<String> = report
                            .skipped
                            .iter()
                            .map(|(n, why)| format!("{n} ({why})"))
                            .collect();
                        this.skills_notice =
                            format!("For “{name}”, left alone: {}.", list.join("; "));
                    }
                    Ok(_) => {}
                    Err(e) => {
                        this.skills_notice = format!("Could not sync skills for “{name}”: {e}")
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn sync_all_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self.accounts.iter().map(|r| r.account.id).collect();
        for id in ids {
            self.sync_skills(id, window, cx);
        }
    }

    pub(crate) fn pick_import_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose a skill folder (contains SKILL.md)".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    this.update(cx, |this, cx| {
                        match skills::import_folder(&dir) {
                            Ok(skill) => {
                                if this.library.iter().any(|s| s.name == skill.name) {
                                    this.skills_notice = format!(
                                        "A skill named “{}” already exists. Remove it first or rename the folder's skill.",
                                        skill.name
                                    );
                                } else {
                                    this.skills_notice.clear();
                                    this.import_source = None;
                                    this.import_replaces = false;
                                    this.import_candidate = Some(skill);
                                }
                            }
                            Err(e) => this.skills_notice = format!("Could not import: {e}"),
                        }
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    pub(crate) fn confirm_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(skill) = self.import_candidate.take() else {
            return;
        };
        let source = self.import_source.take();
        self.import_replaces = false;
        match skills::save_to_library(&self.library_dir, &skill) {
            Ok(()) => {
                if let Some(url) = source {
                    let _ = skills::save_source(&self.library_dir, &skill.name, &url);
                }
                self.git_found.retain(|s| s.name != skill.name);
                self.reload_library();
                self.sync_all_skills(window, cx);
            }
            Err(e) => self.skills_notice = format!("Could not save the skill: {e}"),
        }
        cx.notify();
    }

    pub(crate) fn remove_imported(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if skills::remove_from_library(&self.library_dir, &name).is_ok() {
            self.reload_library();
            self.sync_all_skills(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn view_skills(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut list = div().flex().flex_col().gap_2();
        for (i, s) in self.library.iter().enumerate() {
            let name = s.name.clone();
            let imported = s.source == Source::Imported;
            let previewing = self.skill_preview.as_deref() == Some(s.name.as_str());
            let mut toggles = div().flex().flex_wrap().gap_1p5().items_center().child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Enabled for"),
            );
            for r in &self.accounts {
                let id = r.account.id;
                let on = self.skill_enabled(id, &s.name);
                let n = name.clone();
                toggles = toggles.child(chip(
                    ("sk-acct", i * 1000 + id as usize),
                    r.account.name.clone(),
                    on,
                    &theme,
                    cx.listener(move |this, _, window, cx| {
                        this.toggle_skill(id, n.clone(), window, cx)
                    }),
                ));
            }
            let (n1, n2) = (name.clone(), name.clone());
            let mut head = div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .font_family(theme.mono_font_family.clone())
                        .child(format!("/{}", s.name)),
                )
                .child(
                    div()
                        .text_xs()
                        .px_1p5()
                        .rounded_full()
                        .bg(if imported {
                            theme.primary.opacity(0.16)
                        } else {
                            theme.muted
                        })
                        .text_color(if imported {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        })
                        .child(if imported { "yours" } else { "bundled" }),
                )
                .child(div().flex_1())
                .child(
                    Button::new(("sk-prev", i))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(if previewing {
                            IconName::EyeOff
                        } else {
                            IconName::Eye
                        }))
                        .label(if previewing { "Hide" } else { "Preview" })
                        .on_click(cx.listener(move |this, _, _w, cx| {
                            this.skill_preview =
                                if this.skill_preview.as_deref() == Some(n1.as_str()) {
                                    None
                                } else {
                                    Some(n1.clone())
                                };
                            cx.notify();
                        })),
                );
            if imported && self.skill_sources.contains_key(&s.name) {
                let n3 = name.clone();
                head = head.child(
                    Button::new(("sk-upd", i))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(IconName::RefreshCw))
                        .label("Update")
                        .tooltip("Fetch the latest version from its git repository")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.update_skill(n3.clone(), window, cx)
                        })),
                );
            }
            if imported {
                head = head.child(
                    widgets::icon_button(("sk-rm", i), IconName::Trash, "Remove skill")
                        .xsmall()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.remove_imported(n2.clone(), window, cx)
                        })),
                );
            }
            let mut card = widgets::card(&theme)
                .gap_2()
                .child(head)
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(s.description.clone()),
                )
                .child(toggles);
            if previewing {
                card = card.child(preview_box(&s.content, i, &theme, window, cx));
            }
            list = list.child(card);
        }

        let mut page = div()
            .w_full()
            .max_w(px(720.))
            .flex()
            .flex_col()
            .gap_5()
            .p_8()
            .child(widgets::page_header(
                "Skills",
                "Skills are installed into each account's own skills folder. Type / in the chat box to use one. Skills you wrote yourself are never overwritten.",
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("import-skill")
                            .small()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("Import…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_import_folder(window, cx)),
                            ),
                    )
                    .child(widgets::icon_button("skills-back", IconName::X, "Close").on_click(
                        cx.listener(|this, _, _w, cx| {
                            this.screen = Screen::Workbench;
                            cx.notify();
                        }),
                    )),
                &theme,
            ));
        // ---- suggestions for the open project ----
        let suggested: Vec<(String, usize)> = self
            .skill_suggestions
            .iter()
            .filter(|sg| {
                self.library.iter().any(|s| s.name == sg.skill)
                    && self
                        .accounts
                        .iter()
                        .any(|r| !self.skill_enabled(r.account.id, sg.skill))
            })
            .map(|sg| (sg.skill.to_string(), sg.files))
            .collect();
        if !suggested.is_empty() {
            let mut row = div().flex().flex_wrap().gap_1p5();
            for (i, (name, files)) in suggested.into_iter().enumerate() {
                row = row.child(
                    Button::new(("sk-sug", i))
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label(format!("/{name} ({files} files)"))
                        .tooltip("Enable for every account")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.enable_everywhere(&name, window, cx)
                        })),
                );
            }
            page = page.child(
                widgets::card(&theme)
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Suggested for this project"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Based on the files in the open folder. Click to turn a skill on for all accounts."),
                    )
                    .child(row),
            );
        }
        // ---- import from git ----
        let mut git_card = widgets::card(&theme)
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child("Import from a git repository"),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.git_input)))
                    .child(
                        Button::new("git-fetch")
                            .small()
                            .icon(Icon::new(IconName::GitBranch))
                            .label(if self.git_busy {
                                "Fetching…"
                            } else {
                                "Fetch"
                            })
                            .disabled(self.git_busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.fetch_from_git(window, cx)),
                            ),
                    ),
            );
        if !self.git_found.is_empty() {
            let mut found = div().flex().flex_col().gap_1();
            for (i, s) in self.git_found.iter().enumerate() {
                found = found.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_sm()
                                .child(format!("/{}", s.name)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(s.description.clone()),
                        )
                        .child(
                            Button::new(("git-review", i))
                                .xsmall()
                                .label("Review")
                                .on_click(
                                    cx.listener(move |this, _, _w, cx| this.review_found(i, cx)),
                                ),
                        ),
                );
            }
            git_card = git_card.child(found);
        }
        page = page.child(git_card);
        if let Some(c) = &self.import_candidate {
            page = page.child(
                widgets::card(&theme)
                    .gap_3()
                    .border_color(theme.primary.opacity(0.6))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(if self.import_replaces {
                                format!("Update “/{}” with the new version?", c.name)
                            } else {
                                format!("Add “/{}” to your library?", c.name)
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Review the instructions below. Only SKILL.md is imported; any scripts in that folder are left behind."),
                    )
                    .child(preview_box(&c.content, 9999, &theme, window, cx))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("import-ok")
                                    .primary()
                                    .label(if self.import_replaces { "Update" } else { "Add to library" })
                                    .on_click(cx.listener(|this, _, window, cx| this.confirm_import(window, cx))),
                            )
                            .child(
                                Button::new("import-cancel")
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _w, cx| {
                                        this.import_candidate = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        div()
            .id("skills-page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(page.child(list))
    }
}

fn preview_box(
    content: &str,
    id: usize,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let text = div()
        .id(("sk-text", id))
        .max_h(px(260.))
        .overflow_y_scroll()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .children(content.lines().map(|l| div().child(l.to_string())));
    super::own_scroll(
        ("sk-text-wrap", id),
        super::with_scrollbar(("sk-text-bar", id), text, window, cx),
    )
    .into_any_element()
}

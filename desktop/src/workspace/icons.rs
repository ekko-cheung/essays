use essays_core::notebook::Notebook;
use gpui_kit::{
    assets::IconName,
    component::{
        Icon, IndexPath, Sizable, StyledExt,
        searchable_list::SearchableListItem,
        select::{SearchableVec, SelectState},
    },
    *,
};

const CHOICES: &[(&str, &str, IconName)] = &[
    ("archive", "Archive", IconName::Archive),
    ("book-open", "Book", IconName::BookOpen),
    ("bookmark", "Bookmark", IconName::Bookmark),
    ("briefcase", "Briefcase", IconName::Briefcase),
    ("check", "Check", IconName::Check),
    ("clock", "Clock", IconName::Clock),
    ("code", "Code", IconName::Code),
    ("file-text", "Document", IconName::FileText),
    ("flag", "Flag", IconName::Flag),
    ("folder", "Folder", IconName::Folder),
    ("heart", "Heart", IconName::Heart),
    ("house", "Home", IconName::House),
    ("lightbulb", "Lightbulb", IconName::Lightbulb),
    ("pause", "Pause", IconName::Pause),
    ("play", "Play", IconName::Play),
    ("rocket", "Rocket", IconName::Rocket),
    ("graduation-cap", "School", IconName::GraduationCap),
    ("star", "Star", IconName::Star),
    ("target", "Target", IconName::Target),
    ("x", "X", IconName::X),
    ("zap", "Zap", IconName::Zap),
];

pub(super) fn default_status_icon(id: &str) -> IconName {
    match id {
        "status-active" => IconName::Play,
        "status-on-hold" => IconName::Pause,
        "status-complete" => IconName::Check,
        "status-dropped" => IconName::X,
        _ => IconName::Flag,
    }
}

fn resolve(icon: Option<&str>, fallback: IconName) -> IconName {
    icon.and_then(|key| CHOICES.iter().find(|(id, _, _)| *id == key))
        .map_or(fallback, |(_, _, icon)| *icon)
}

pub(super) fn status_icon(id: &str, icon: Option<&str>) -> IconName {
    resolve(icon, default_status_icon(id))
}

pub(super) fn notebook_icon(notebook: &Notebook) -> IconName {
    resolve(notebook.icon.as_deref(), IconName::Book)
}

#[derive(Clone)]
pub(super) struct IconChoice {
    value: Option<SharedString>,
    label: &'static str,
    icon: IconName,
}

impl IconChoice {
    fn content(&self) -> impl IntoElement {
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .child(Icon::new(self.icon).small())
            .child(self.label)
    }
}

impl SearchableListItem for IconChoice {
    type Value = Option<SharedString>;

    fn title(&self) -> SharedString {
        self.label.into()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.content().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.content()
    }
}

pub(super) fn picker(
    default: IconName,
    current: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<SearchableVec<IconChoice>>> {
    let mut choices = vec![IconChoice {
        value: None,
        label: "Default",
        icon: default,
    }];
    choices.extend(CHOICES.iter().map(|&(id, label, icon)| IconChoice {
        value: Some(id.into()),
        label,
        icon,
    }));
    let selected = choices
        .iter()
        .position(|choice| choice.value.as_deref() == current)
        .unwrap_or_else(|| {
            choices.push(IconChoice {
                value: current.map(SharedString::from),
                label: "Current icon",
                icon: default,
            });
            choices.len() - 1
        });
    cx.new(|cx| {
        SelectState::new(
            SearchableVec::from(choices),
            Some(IndexPath::new(selected)),
            window,
            cx,
        )
    })
}

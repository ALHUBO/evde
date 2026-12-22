use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io;
use std::path::PathBuf;

use iced::keyboard;
use iced::widget::{button, center, column, container, row, scrollable, text};
use iced::{Element, Fill};

use environment_files::{ENV_FILE, EnvironmentFiles, activate_variant};

mod editor;
mod environment_files;
mod theme;

#[derive(Default)]
enum Screen {
    #[default]
    Home,
    Environment,
    EditEnvironment,
}

#[derive(Debug, Clone)]
enum Message {
    OpenEnvironment,
    CreateEnvironment,
    EditEnvironment(OsString),
    ActivateVariant(OsString),
    GoHome,
    Refresh,
    Editor(editor::Message),
}

struct App {
    screen: Screen,
    directory: io::Result<PathBuf>,
    files: Option<EnvironmentFiles>,
    error: Option<String>,
    notice: Option<String>,
    editor: Option<editor::Editor>,
}

impl App {
    fn new() -> Self {
        let directory = std::env::current_exe().and_then(|mut executable| {
            executable
                .pop()
                .then_some(executable)
                .ok_or_else(|| io::Error::other("The executable has no parent directory"))
        });
        let mut app = Self {
            screen: Screen::Home,
            directory,
            files: None,
            error: None,
            notice: None,
            editor: None,
        };
        app.refresh();
        app
    }

    fn refresh(&mut self) {
        self.error = None;
        self.notice = None;
        self.files = None;
        let result = match &self.directory {
            Ok(directory) => EnvironmentFiles::read(directory),
            Err(error) => {
                self.error = Some(format!("Could not locate the executable: {error}"));
                return;
            }
        };

        match result {
            Ok(files) => self.files = Some(files),
            Err(error) => self.error = Some(format!("Could not list environment files: {error}")),
        }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::OpenEnvironment => {
                self.editor = None;
                self.screen = Screen::Environment;
                self.refresh();
            }
            Message::CreateEnvironment => {
                if let Ok(directory) = &self.directory {
                    let result = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(directory.join(ENV_FILE));
                    self.refresh();
                    if let Err(error) = result
                        && !self.files.as_ref().is_some_and(|files| files.has_env)
                    {
                        self.error = Some(format!("Could not create .env: {error}"));
                    }
                }
            }
            Message::EditEnvironment(name) => {
                if let Ok(directory) = &self.directory {
                    match editor::Editor::open(&directory.join(&name)) {
                        Ok(editor) => {
                            self.editor = Some(editor);
                            self.screen = Screen::EditEnvironment;
                        }
                        Err(error) => {
                            self.notice = None;
                            self.error = Some(format!(
                                "Could not open {}: {error}",
                                name.to_string_lossy()
                            ));
                        }
                    }
                }
            }
            Message::ActivateVariant(name) => {
                if let Ok(directory) = &self.directory {
                    let result = activate_variant(directory, &name);
                    self.refresh();
                    match result {
                        Ok(()) => {
                            self.notice = Some(format!(
                                "{} is now the active .env.",
                                name.to_string_lossy()
                            ))
                        }
                        Err(error) => {
                            self.error = Some(format!(
                                "Could not activate {}: {error}",
                                name.to_string_lossy()
                            ))
                        }
                    }
                }
            }
            Message::Editor(message) => {
                if let Some(editor) = &mut self.editor
                    && editor.update(message)
                {
                    self.editor = None;
                    self.screen = Screen::Environment;
                    self.refresh();
                }
            }
            Message::GoHome => self.screen = Screen::Home,
            Message::Refresh => self.refresh(),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        match self.screen {
            Screen::Home => center(
                container(
                    column![
                        text("EnvironmentX").size(42),
                        button(text("Environment").size(17))
                            .padding([12, 22])
                            .on_press(Message::OpenEnvironment),
                    ]
                    .spacing(22),
                )
                .padding(36)
                .width(400)
                .style(theme::panel),
            )
            .into(),
            Screen::Environment => self.environment_view(),
            Screen::EditEnvironment => self.editor.as_ref().map_or_else(
                || self.environment_view(),
                |editor| editor.view().map(Message::Editor),
            ),
        }
    }

    fn environment_view(&self) -> Element<'_, Message> {
        let mut content = column![
            row![
                button("Home")
                    .style(button::secondary)
                    .on_press(Message::GoHome),
                text("Environment").size(30).width(Fill),
                button("Refresh")
                    .style(button::secondary)
                    .on_press(Message::Refresh),
            ]
            .spacing(14)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(20);

        if let Ok(directory) = &self.directory {
            content = content.push(text(directory.to_string_lossy().into_owned()).size(14));
        }

        if let Some(error) = &self.error {
            content = content.push(text(error).style(text::danger));
        }
        if let Some(notice) = &self.notice {
            content = content.push(text(notice).style(text::success));
        }

        if let Some(files) = &self.files {
            let (status, action, message) = if files.has_env {
                (
                    "Available",
                    "Edit environment",
                    Message::EditEnvironment(ENV_FILE.into()),
                )
            } else {
                ("Missing", "Create .env", Message::CreateEnvironment)
            };

            let file_control = row![
                column![text(ENV_FILE).size(22), text(status).size(14)]
                    .spacing(4)
                    .width(Fill),
                button(action).padding([10, 16]).on_press(message),
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center);

            let mut file_list = column![text("Environment variants").size(20)].spacing(10);
            if files.variants.is_empty() {
                file_list = file_list.push(text("No .env variants found.").size(14));
            }

            for name in &files.variants {
                file_list = file_list.push(
                    container(
                        row![
                            text(name.to_string_lossy()).size(15).width(Fill),
                            button("Convertir en .env")
                                .style(button::secondary)
                                .on_press(Message::ActivateVariant(name.clone())),
                            button("Editar").on_press(Message::EditEnvironment(name.clone())),
                        ]
                        .spacing(10)
                        .align_y(iced::Alignment::Center),
                    )
                    .width(Fill)
                    .padding([10, 14])
                    .style(theme::panel),
                );
            }

            content = content
                .push(
                    container(file_control)
                        .width(Fill)
                        .padding(18)
                        .style(theme::panel),
                )
                .push(file_list);
        }

        scrollable(
            container(container(content).max_width(720).width(Fill))
                .center_x(Fill)
                .padding(28),
        )
        .into()
    }
}

fn main() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("EnvironmentX")
        .theme(theme::app_theme())
        .subscription(|app| {
            if app.editor.is_none() {
                return iced::Subscription::none();
            }
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key: keyboard::Key::Character(key),
                    modifiers,
                    ..
                }) if key.eq_ignore_ascii_case("z") && modifiers == keyboard::Modifiers::CTRL => {
                    Some(Message::Editor(editor::Message::Undo))
                }
                _ => None,
            })
        })
        .window_size((760.0, 520.0))
        .run()
}

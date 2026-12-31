//! What the user sees: the question before anything starts, and during a session the bar that says
//! who is watching, ends it with one button and carries the conversation.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

use gtk4::{self as gtk, glib, prelude::*};
use midas_agent_core::companion::Question;
use midas_protocol::remote::{MAX_CHAT_CHARS, chat_valid};
use uuid::Uuid;

/// From the service, for whoever sits here.
pub enum Notice {
    Ask(Question),
    /// The session that was agreed to runs now.
    Begin,
    Chat(String),
    Close,
}

/// What the user did.
pub enum Deed {
    Answer(Uuid, Option<bool>),
    Said(String),
    End,
}

/// A window that just appeared must not take a click or a key meant for something else.
const REST: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(100);

struct Texts {
    title: &'static str,
    wants: fn(&str) -> String,
    customer: &'static str,
    can: &'static str,
    list: [&'static str; 3],
    expires: fn(u64) -> String,
    allow: &'static str,
    decline: &'static str,
    watching: fn(&str, &str) -> String,
    end: &'static str,
    messages: &'static str,
    message: &'static str,
    send: &'static str,
    you: &'static str,
}

const HUNGARIAN: Texts = Texts {
    title: "MIDAS távsegítés",
    wants: |who| format!("{who} kapcsolódni szeretne a gépedhez"),
    customer: "Szervezet:",
    can: "Ha engedélyezed, a technikus:",
    list: [
        "látja a képernyődet",
        "használhatja az egeret és a billentyűzetet",
        "a programokat a te jogosultságoddal indítja",
    ],
    expires: |seconds| {
        format!("A kérés {seconds} másodperc múlva lejár. Lejáratkor nem jön létre kapcsolat.")
    },
    allow: "Engedélyezés",
    decline: "Elutasítás",
    watching: |who, customer| format!("{who} ({customer}) látja és vezérli a gépedet."),
    end: "Befejezés",
    messages: "Üzenetek",
    message: "Üzenet",
    send: "Küldés",
    you: "Te",
};

const ENGLISH: Texts = Texts {
    title: "MIDAS remote support",
    wants: |who| format!("{who} wants to connect to your computer"),
    customer: "Organisation:",
    can: "If you allow it, the technician can:",
    list: [
        "see your screen",
        "use the mouse and keyboard",
        "start programs with your permissions",
    ],
    expires: |seconds| {
        format!("The request expires in {seconds} seconds. No connection is made then.")
    },
    allow: "Allow",
    decline: "Decline",
    watching: |who, customer| format!("{who} ({customer}) can see and control your computer."),
    end: "End",
    messages: "Messages",
    message: "Message",
    send: "Send",
    you: "You",
};

fn texts() -> &'static Texts {
    let hungarian = glib::language_names()
        .first()
        .is_some_and(|name| name.starts_with("hu"));
    if hungarian { &HUNGARIAN } else { &ENGLISH }
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(60)
        .build()
}

struct Asking {
    window: gtk::Window,
    request: Uuid,
    until: Instant,
    opened: Instant,
    allow: gtk::Button,
    left: gtk::Label,
}

struct Bar {
    window: gtk::Window,
    talk: gtk::Box,
    history: gtk::TextBuffer,
    technician: String,
}

#[derive(Default)]
struct State {
    asking: Option<Asking>,
    /// The one who was allowed, for the bar.
    allowed: Option<(String, String)>,
    bar: Option<Bar>,
}

/// Shows windows until the service leaves. It has to run on the program's first thread.
pub fn run(notices: Receiver<Notice>, deeds: Sender<Deed>) -> Result<(), glib::BoolError> {
    gtk::init()?;
    let texts = texts();
    let main = glib::MainLoop::new(None, false);
    let state = Rc::new(RefCell::new(State::default()));
    let quit = main.clone();
    glib::timeout_add_local(LOOK, move || {
        loop {
            match notices.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    quit.quit();
                    return glib::ControlFlow::Break;
                }
                Ok(notice) => take(notice, texts, &state, &deeds),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
            }
        }
        tick(texts, &state, &deeds);
        glib::ControlFlow::Continue
    });
    main.run();
    Ok(())
}

fn take(notice: Notice, texts: &'static Texts, state: &Rc<RefCell<State>>, deeds: &Sender<Deed>) {
    match notice {
        Notice::Ask(question) => {
            close(state);
            ask(&question, texts, state, deeds);
        }
        Notice::Begin => {
            let allowed = state.borrow_mut().allowed.take();
            if let Some((who, customer)) = allowed {
                let bar = bar(&who, &customer, texts, deeds);
                state.borrow_mut().bar = Some(bar);
            }
        }
        Notice::Chat(text) => {
            if let Some(bar) = &state.borrow().bar {
                add(&bar.history, &bar.technician, &text);
                bar.talk.set_visible(true);
            }
        }
        Notice::Close => close(state),
    }
}

fn close(state: &Rc<RefCell<State>>) {
    // Taken out first: closing a window calls back into here.
    let State { asking, bar, .. } = state.take();
    if let Some(asking) = asking {
        asking.window.destroy();
    }
    if let Some(bar) = bar {
        bar.window.destroy();
    }
}

fn answer(state: &Rc<RefCell<State>>, deeds: &Sender<Deed>, allowed: Option<bool>) {
    let asking = state.borrow_mut().asking.take();
    if let Some(asking) = asking {
        let _ = deeds.send(Deed::Answer(asking.request, allowed));
        asking.window.destroy();
    }
}

fn tick(texts: &Texts, state: &Rc<RefCell<State>>, deeds: &Sender<Deed>) {
    let expired = {
        let state = state.borrow();
        let Some(asking) = &state.asking else {
            return;
        };
        let left = asking.until.saturating_duration_since(Instant::now());
        asking.left.set_label(&(texts.expires)(left.as_secs()));
        asking.allow.set_sensitive(asking.opened.elapsed() >= REST);
        left.is_zero()
    };
    if expired {
        answer(state, deeds, None);
    }
}

fn ask(
    question: &Question,
    texts: &'static Texts,
    state: &Rc<RefCell<State>>,
    deeds: &Sender<Deed>,
) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for margin in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
        content.set_property(margin, 20);
    }
    let heading = label(&(texts.wants)(&question.operator));
    heading.add_css_class("title-2");
    content.append(&heading);
    content.append(&label(&format!("{} {}", texts.customer, question.customer)));
    content.append(&label(texts.can));
    for one in texts.list {
        content.append(&label(&format!("• {one}")));
    }
    let left = label(&(texts.expires)(question.seconds));
    content.append(&left);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    buttons.set_halign(gtk::Align::End);
    let allow = gtk::Button::with_label(texts.allow);
    allow.set_sensitive(false);
    let decline = gtk::Button::with_label(texts.decline);
    buttons.append(&allow);
    buttons.append(&decline);
    content.append(&buttons);

    let window = gtk::Window::builder()
        .title(texts.title)
        .resizable(false)
        .child(&content)
        .build();
    for (button, allowed) in [(&allow, true), (&decline, false)] {
        let (state, deeds) = (state.clone(), deeds.clone());
        let names = (question.operator.clone(), question.customer.clone());
        button.connect_clicked(move |_| {
            if allowed {
                state.borrow_mut().allowed = Some(names.clone());
            }
            answer(&state, &deeds, Some(allowed));
        });
    }
    let (closing, deed) = (state.clone(), deeds.clone());
    window.connect_close_request(move |_| {
        answer(&closing, &deed, Some(false));
        glib::Propagation::Proceed
    });
    let now = Instant::now();
    state.borrow_mut().asking = Some(Asking {
        window: window.clone(),
        request: question.request,
        until: now + Duration::from_secs(question.seconds),
        opened: now,
        allow,
        left,
    });
    // Enter on a window that takes somebody by surprise is a no.
    gtk::prelude::GtkWindowExt::set_focus(&window, Some(&decline));
    window.present();
    keep_above(&window);
}

fn add(history: &gtk::TextBuffer, who: &str, text: &str) {
    history.insert(&mut history.end_iter(), &format!("{who}: {text}\n"));
}

fn bar(who: &str, customer: &str, texts: &'static Texts, deeds: &Sender<Deed>) -> Bar {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for margin in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
        content.set_property(margin, 8);
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.append(&label(&(texts.watching)(who, customer)));
    let messages = gtk::Button::with_label(texts.messages);
    row.append(&messages);
    let end = gtk::Button::with_label(texts.end);
    end.add_css_class("destructive-action");
    row.append(&end);
    content.append(&row);

    let talk = gtk::Box::new(gtk::Orientation::Vertical, 6);
    talk.set_visible(false);
    let history = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let above = label(texts.messages);
    above.set_mnemonic_widget(Some(&history));
    talk.append(&above);
    let scroll = gtk::ScrolledWindow::builder()
        .min_content_height(140)
        .child(&history)
        .build();
    talk.append(&scroll);
    let write = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let entry = gtk::Entry::builder()
        .hexpand(true)
        .max_length(i32::try_from(MAX_CHAT_CHARS).unwrap_or(i32::MAX))
        .build();
    let before = label(texts.message);
    before.set_mnemonic_widget(Some(&entry));
    write.append(&before);
    let send = gtk::Button::with_label(texts.send);
    write.append(&entry);
    write.append(&send);
    talk.append(&write);
    content.append(&talk);

    let buffer = history.buffer();
    let say = {
        let (entry, buffer, deeds) = (entry.clone(), buffer.clone(), deeds.clone());
        move || {
            let text = entry.text().trim().to_owned();
            if chat_valid(&text) {
                add(&buffer, texts.you, &text);
                let _ = deeds.send(Deed::Said(text));
                entry.set_text("");
            }
        }
    };
    let again = say.clone();
    entry.connect_activate(move |_| say());
    send.connect_clicked(move |_| again());
    let shown = talk.clone();
    messages.connect_clicked(move |_| {
        shown.set_visible(!shown.is_visible());
        if shown.is_visible() {
            entry.grab_focus();
        }
    });
    let window = gtk::Window::builder()
        .title(texts.title)
        .resizable(false)
        .child(&content)
        .build();
    let deed = deeds.clone();
    end.connect_clicked(move |_| {
        let _ = deed.send(Deed::End);
    });
    // Closing the bar is ending too: nobody may be watched without it.
    let deed = deeds.clone();
    window.connect_close_request(move |_| {
        let _ = deed.send(Deed::End);
        glib::Propagation::Proceed
    });
    window.present();
    keep_above(&window);
    Bar {
        window,
        talk,
        history: buffer,
        technician: who.to_owned(),
    }
}

/// Asks the window manager for a place above other windows and on every workspace.
fn keep_above(window: &gtk::Window) {
    let id = window
        .surface()
        .and_then(|surface| surface.downcast::<gdk4_x11::X11Surface>().ok())
        .map(|surface| surface.xid());
    if let Some(Err(error)) = id.map(|id| crate::x11::keep_above(id as u32)) {
        eprintln!("the window may be covered by others: {error}");
    }
}

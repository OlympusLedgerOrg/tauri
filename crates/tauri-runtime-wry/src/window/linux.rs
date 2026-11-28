// Copyright 2019-2024 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

use gtk::{prelude::*, subclass::prelude::ObjectSubclassIsExt};
use tao::dpi::LogicalSize;
#[cfg(any(
  target_os = "linux",
  target_os = "dragonfly",
  target_os = "freebsd",
  target_os = "netbsd",
  target_os = "openbsd"
))]
use tao::platform::unix::WindowExtUnix;

impl super::WindowExt for tao::window::Window {
  fn set_enabled(&self, enabled: bool) {
    self.gtk_window().set_sensitive(enabled);
  }

  fn is_enabled(&self) -> bool {
    self.gtk_window().is_sensitive()
  }

  fn center(&self) {
    if let Some(monitor) = self.current_monitor() {
      let window_size = self.outer_size();
      let new_pos = super::calculate_window_center_position(window_size, monitor);
      self.set_outer_position(new_pos);
    }
  }
}

mod imp {
  use gtk::{glib, prelude::*, subclass::prelude::*};
  use std::cell::RefCell;
  use tao::dpi::LogicalSize;

  type OnRoom = Box<dyn Fn(LogicalSize<f32>)>;

  #[derive(Default)]
  pub struct WebviewContainer {
    pub(super) fixed: gtk::Fixed,
    pub(super) on_room: RefCell<Option<OnRoom>>,
  }

  #[glib::object_subclass]
  impl ObjectSubclass for WebviewContainer {
    const NAME: &'static str = "TauriWebviewContainer";
    type Type = super::WebviewContainer;
    type ParentType = gtk::Widget;
  }

  impl ObjectImpl for WebviewContainer {
    fn constructed(&self) {
      self.parent_constructed();
      let obj = self.obj();
      obj.set_overflow(gtk::Overflow::Hidden);
      self.fixed.set_parent(&*obj);
    }

    fn dispose(&self) {
      if self.fixed.parent().is_some() {
        self.fixed.unparent();
      }
    }
  }

  impl WidgetImpl for WebviewContainer {
    fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
      (0, 0, -1, -1)
    }

    fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
      // Set the child size requests before GtkFixed allocates them.
      if let (Some(on_room), Some(room)) = (&*self.on_room.borrow(), super::room_of(width, height))
      {
        on_room(room);
      }
      self.fixed.allocate(width, height, baseline, None);
    }

    fn snapshot(&self, snapshot: &gtk::Snapshot) {
      self.obj().snapshot_child(&self.fixed, snapshot);
    }
  }
}

gtk::glib::wrapper! {
  /// The container of the webviews of a window: a `GtkFixed`, where wry puts each webview at its
  /// bounds.
  ///
  /// A `GtkFixed` asks for the room of its children. That would grow the window and stop it from
  /// shrinking, so this wrapper gives it the available space and clips it to that area.
  pub struct WebviewContainer(ObjectSubclass<imp::WebviewContainer>)
    @extends gtk::Widget,
    @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl WebviewContainer {
  /// `on_room` runs with the room that GTK gives the container, each time it allocates it.
  pub fn new(on_room: impl Fn(LogicalSize<f32>) + 'static) -> Self {
    let container: Self = gtk::glib::Object::new();
    *container.imp().on_room.borrow_mut() = Some(Box::new(on_room));
    container
  }
}

/// Adds the container of the webviews to `window`, if every webview of it is a child: with the
/// `unstable` feature. `on_room` runs when GTK gives the container a new room.
pub fn add_webview_container(
  window: &tao::window::Window,
  on_room: impl Fn(LogicalSize<f32>) + 'static,
) -> Option<gtk::Fixed> {
  if !cfg!(feature = "unstable") {
    return None;
  }
  let container = WebviewContainer::new(on_room);
  container.set_hexpand(true);
  container.set_vexpand(true);
  window.default_vbox()?.append(&container);
  Some(container.imp().fixed.clone())
}

/// The room that an allocation of the container gives, in logical pixels. GTK allocates a widget
/// that it has not laid out yet with a size of 1x1.
fn room_of(width: i32, height: i32) -> Option<LogicalSize<f32>> {
  (width > 1 && height > 1).then_some(LogicalSize::new(width as f32, height as f32))
}

/// The room that GTK gives the webviews of the container that holds `widget`, in logical pixels,
/// once it has allocated them. The inner size of the window also counts the menu bar and,
/// on Wayland, the client-side decorations.
pub fn allocated_room(widget: &impl IsA<gtk::Widget>) -> Option<LogicalSize<f32>> {
  let container = widget.ancestor(WebviewContainer::static_type())?;
  room_of(container.width(), container.height())
}

/// The room of the webviews of `window`, if `widget` is in their container: what GTK gave them.
/// Before GTK allocates the window, the inner size of the window less what the other children of
/// its vbox ask for, the menu bar.
pub fn room(
  window: &tao::window::Window,
  widget: &impl IsA<gtk::Widget>,
) -> Option<LogicalSize<f32>> {
  widget.ancestor(WebviewContainer::static_type())?;
  Some(allocated_room(widget).unwrap_or_else(|| {
    let size = window.inner_size().to_logical::<f32>(window.scale_factor());
    let others: i32 = window.default_vbox().map_or(0, |vbox| {
      std::iter::successors(vbox.first_child(), |child| child.next_sibling())
        .filter(|child| !child.is::<WebviewContainer>())
        .map(|child| child.measure(gtk::Orientation::Vertical, -1).0)
        .sum()
    });
    LogicalSize::new(size.width, (size.height - others as f32).max(1.))
  }))
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::{cell::Cell, rc::Rc, time::Duration};

  fn run_main_loop() {
    for _ in 0..30 {
      let context = gtk::glib::MainContext::default();
      while context.pending() {
        context.iteration(false);
      }
      std::thread::sleep(Duration::from_millis(10));
    }
  }

  // GTK only works on the thread that initialized it, and this is the only test that uses it.
  // Run it with `--ignored` on a machine with a display.
  #[test]
  #[ignore = "needs a display"]
  fn container_asks_for_no_room_and_gives_its_webviews_the_room_in_one_layout_pass() {
    gtk::init().expect("GTK needs a display");

    // a webview that follows the room, as one with `auto_resize` does
    let webview = gtk::DrawingArea::new();
    webview.set_size_request(800, 600);
    let container = WebviewContainer::new({
      let webview = webview.clone();
      move |room| webview.set_size_request(room.width as i32, room.height as i32)
    });
    container.imp().fixed.put(&webview, 0., 0.);
    container.set_vexpand(true);

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    vbox.append(&gtk::Label::new(Some("Menu")));
    vbox.append(&container);
    let window = gtk::Window::new();
    window.set_decorated(false);
    window.set_child(Some(&vbox));
    window.set_default_size(300, 200);
    window.present();
    run_main_loop();

    // the window is smaller than the webview that it holds
    assert_eq!((window.width(), window.height()), (300, 200));
    assert_eq!(webview.allocation().width(), container.allocation().width());

    // a webview has the room in the first frame that draws the container with it
    let drawn = Rc::new(Cell::new(None));
    let frame_clock = window
      .frame_clock()
      .expect("a realized window has a frame clock");
    frame_clock.connect_after_paint({
      let drawn = drawn.clone();
      move |_| {
        if container.allocation().width() == 500 && drawn.get().is_none() {
          drawn.set(Some((webview.allocation(), container.allocation())));
        }
      }
    });
    window.set_default_size(500, 400);
    run_main_loop();
    let (webview, container) = drawn
      .get()
      .expect("the container was drawn with its new room");
    assert_eq!(
      (webview.width(), webview.height()),
      (container.width(), container.height())
    );
  }
}

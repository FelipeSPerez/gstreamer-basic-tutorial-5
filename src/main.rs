use gtk::prelude::*;
use relm4::prelude::*;

use gst::glib;
use gst::prelude::*;

// ----------- MODEL -----------
struct AppModel {
    paintable: gtk::gdk::Paintable, // The widget where our video will be displayed
    playbin: gst::Element,          // Our one and only pipeline
    state: gst::State,              // Current state of the pipeline
    position: Option<gst::ClockTime>, // Position of the clip
    duration: Option<gst::ClockTime>, // Duration of the clip
    adjustment: gtk::Adjustment,    // Needed for the scale/slider
    _bus_watch_guard: Option<gst::bus::BusWatchGuard>, // Needed so that the BusWatchGuard for the DurationChanged message is not dropped
}

// ----------- MESSAGES -----------
#[derive(Debug)]
enum Msg {
    Play,
    Pause,
    Stop,
    UpdatePosition(gst::ClockTime),
    UpdateDuration,
    InvalidatePosition,
    InvalidateDuration,
}

// ----------- COMPONENT -----------
#[relm4::component]
impl SimpleComponent for AppModel {
    type Init = AppModel; // The parameter used to initialize the component.
    type Input = Msg; // The message type that the component accepts as inputs.
    type Output = (); // The message type that the component provides as outputs.

    view! {
        gtk::Window {
            set_title: Some("GTK4 (Relm4) + GStreamer"),
            set_default_size: (640, 360),

            gtk::Box {
                set_orientation: gtk::Orientation::Vertical,
                set_spacing: 5,
                set_margin_all: 5,

                // Video area
                gtk::Picture {
                    set_paintable: Some(&model.paintable), // Render whatever is in the paintable saved in our model

                    #[watch]
                    set_visible: matches!(model.state, gst::State::Playing | gst::State::Paused),
                },

                gtk::Scale {
                    set_adjustment: &model.adjustment,// Manage the Scale with the adjustment saved in our model
                    set_digits: 0,
                    set_draw_value: false,

                    #[watch]
                    set_visible: matches!(model.state, gst::State::Playing | gst::State::Paused),
                },

                gtk::Label {
                    set_margin_all: 5,

                    #[watch]
                    set_label: &format!("{} / {}",
                        model.position.display(),
                        model.duration.display()),

                    #[watch]
                    set_visible: matches!(model.state, gst::State::Playing | gst::State::Paused),
                },

                // Controls
                gtk::Box {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_spacing: 10,
                    set_halign: gtk::Align::Center,

                    //Play
                    gtk::Button {
                        gtk::Image::from_icon_name("media-playback-start"),
                        connect_clicked => Msg::Play,
                    },

                    //Pause
                    gtk::Button {
                        gtk::Image::from_icon_name("media-playback-pause"),
                        connect_clicked => Msg::Pause,
                    },

                    //Stop
                    gtk::Button {
                        gtk::Image::from_icon_name("media-playback-stop"),
                        connect_clicked => Msg::Stop,
                    },

                },
            }
        }
    }

    fn init(
        mut model: Self::Init, //mut because we will save the BusWatchGuard inside it
        _root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        //Add a glib timeout for querying the current position every 100 ms
        {
            let playbin = model.playbin.clone();
            let sender = sender.clone();

            glib::timeout_add_local(std::time::Duration::from_millis(100), {
                move || {
                    match playbin.query_position::<gst::ClockTime>() {
                        Some(p) => {
                            sender.input(Msg::UpdatePosition(p));
                        }
                        None => {
                            sender.input(Msg::InvalidatePosition);
                        }
                    }
                    glib::ControlFlow::Continue
                }
            });
        }

        //Add a watch for the gstreamer bus, and if the duration changed, send a message to invalidate the current duration
        {
            let bus = model.playbin.bus().unwrap();
            let sender = sender.clone();
            let guard = bus
                .add_watch(move |_, msg| {
                    if let gst::MessageView::DurationChanged(_) = msg.view() {
                        sender.input(Msg::InvalidateDuration);
                    }
                    glib::ControlFlow::Continue
                })
                .expect("Failed to add watch guard for DurationChanged");

            model._bus_watch_guard = Some(guard); // If we don't save the guard in this step, rust will drop the variable
            // and if the guard is dropped then gstreamer will silently remove this watch and the message is never sent
        }

        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    //This function is called each time the app receives a Message
    fn update(&mut self, msg: Msg, sender: ComponentSender<Self>) {
        match msg {
            Msg::Play => {
                self.playbin.set_state(gst::State::Playing).unwrap();
                self.state = gst::State::Playing;
            }
            Msg::Pause => {
                self.playbin.set_state(gst::State::Paused).unwrap();
                self.state = gst::State::Paused;
            }
            Msg::Stop => {
                self.playbin.set_state(gst::State::Null).unwrap();
                self.state = gst::State::Null;

                // Invalidate the duration and position directly (we could sent messages instead)
                self.duration = None;
                self.position = None;
            }
            Msg::UpdatePosition(p) => {
                self.position = Some(p);

                //Update the value of the adjustment using the position
                self.adjustment.set_value(p.seconds_f64());

                //Each time the position changed
                //check if the duration is still valid,
                //and if not update it
                if self.duration.is_none() {
                    sender.input(Msg::UpdateDuration);
                }
            }
            Msg::UpdateDuration => {
                self.duration = self.playbin.query_duration::<gst::ClockTime>();

                //If the duration has some value, use it as the upper value of the ajustment
                if let Some(d) = self.duration {
                    self.adjustment.set_upper(d.seconds_f64());
                }
            }
            Msg::InvalidatePosition => {
                self.position = None;
            }
            Msg::InvalidateDuration => {
                self.duration = None;
            }
        }
    }
}

// ----------- MAIN -----------
fn main() {
    // Initialize GStreamer
    gst::init().expect("Failed to init GStreamer");

    //Create playbin
    let uri = "https://gstreamer.freedesktop.org/data/media/sintel_trailer-480p.webm";
    let playbin = gst::ElementFactory::make("playbin")
        .property("uri", uri)
        .build()
        .expect("Failed to create playbin");

    //Create the gtk4paintablesink (in this case it replaces gtkglsink and/or glsinkbin)
    let sink = gst::ElementFactory::make("gtk4paintablesink")
        .name("paintablesink")
        .build()
        .expect("Failed to create gtk4paintablesink");

    // gtk4paintablesink exposes a GdkPaintable that GTK can render
    // we will save it inside our appmodel so that the gtk::Picture in our view can render it
    let paintable: gtk::gdk::Paintable = sink.property("paintable");

    //Set the gtk4paintablesink as the property video-sink (the video output element to use) of the pipeline/playbin
    //Note: You can check its available properties using "gst-inspect-1.0 playbin" in a terminal
    //
    //playbin stores its own reference to the sink (GObject refcounted),
    //so the Rust variable (sink) can be dropped safely.
    playbin.set_property("video-sink", &sink);

    //Create the relm4 app
    let app = RelmApp::new("relm4.example.gstreamer");

    //Placeholder for the adjustment, we will save it inside our appmodel so that the gtk::Scale in our view uses its values
    let adjustment = gtk::Adjustment::new(
        0.0,  // value (position)
        0.0,  // lower
        1.0,  // upper (temporary until duration is known)
        1.0,  // step increment
        10.0, // page increment
        0.0,
    );

    //Create the model and run the application
    app.run::<AppModel>(AppModel {
        paintable,
        playbin,
        state: gst::State::Null,
        position: None,
        duration: None,
        adjustment,
        _bus_watch_guard: None,
    });
}

//! "Abilita VLAN scan" in the scan panel (shown only when the scan's
//! interface can carry VLANs): the VLANs heard on the cable, to tick, and
//! how the computer gets an address in them. On two rows (short window) the
//! options open from a button beside the target.

use std::rc::Rc;

use adw::prelude::*;

use super::Window;
use crate::vlan::{Addressing, LISTEN_SECONDS};

/// The list of VLANs scrolls past this height (five rows, about), and so
/// does the status (four lines): the devices found need room above them.
const LIST_HEIGHT: i32 = 132;
const STATUS_HEIGHT: i32 = 64;
const STATUS_LINES: usize = 4;

pub struct VlanWidgets {
    /// Every option, moved between the panel and the compact popover.
    container: gtk::Box,
    enable: gtk::CheckButton,
    options: gtk::Box,
    title: gtk::Label,
    all: gtk::Button,
    /// A checkbox per VLAN heard or ticked.
    list: gtk::Box,
    list_scroll: gtk::ScrolledWindow,
    refresh: gtk::Button,
    spinner: adw::Spinner,
    tag_entry: gtk::Entry,
    addressing: adw::ToggleGroup,
    address_entry: gtk::Entry,
    /// Said in place of the address with more than one VLAN.
    dhcp_note: gtk::Label,
    status_icon: gtk::Image,
    status: gtk::Label,
    status_scroll: gtk::ScrolledWindow,
    deactivate: gtk::Button,
    /// Where the options sit in the full panel.
    pub full_slot: gtk::Box,
    popover_slot: gtk::Box,
    /// The options' button on two rows.
    pub compact_button: gtk::MenuButton,
}

impl VlanWidgets {
    pub fn set_sensitive(&self, sensitive: bool) {
        self.container.set_sensitive(sensitive);
    }
}

pub fn build() -> VlanWidgets {
    let enable = gtk::CheckButton::with_label("Abilita VLAN scan");

    let title = gtk::Label::new(None);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.add_css_class("caption");
    title.add_css_class("dim-label");
    let all = gtk::Button::with_label("Tutte");
    all.add_css_class("flat");
    all.add_css_class("small-button");
    all.set_valign(gtk::Align::Center);
    all.set_tooltip_text(Some(
        "Spunta tutte le VLAN sentite sul cavo, o togli tutte le spunte",
    ));
    let refresh = gtk::Button::from_icon_name("netscout-refresh-symbolic");
    refresh.add_css_class("flat");
    refresh.set_tooltip_text(Some(&format!(
        "Ascolta di nuovo il cavo per {LISTEN_SECONDS} secondi"
    )));
    let spinner = adw::Spinner::new();
    spinner.set_visible(false);
    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    title_row.append(&title);
    title_row.append(&all);
    title_row.append(&spinner);
    title_row.append(&refresh);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let list_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(LIST_HEIGHT)
        .child(&list)
        .build();

    let tag_entry = gtk::Entry::builder()
        .placeholder_text("Aggiungi tag (es. 24, 78)")
        .tooltip_text("ID di VLAN non sentite sul cavo (1–4094), separati da virgole; Invio per aggiungerle spuntate")
        .build();
    let addressing = adw::ToggleGroup::builder().homogeneous(true).build();
    addressing.add(adw::Toggle::builder().label("DHCP").name("dhcp").build());
    addressing.add(adw::Toggle::builder().label("Fisso").name("manual").build());
    addressing.set_active_name(Some("dhcp"));
    addressing.set_tooltip_text(Some(
        "Come ottenere un indirizzo nella VLAN: dal suo DHCP o uno fisso scritto qui",
    ));
    let address_entry = gtk::Entry::builder()
        .placeholder_text("172.20.20.250/24")
        .tooltip_text("Un indirizzo libero nella VLAN, con il prefisso della sua rete")
        .build();

    let dhcp_note = gtk::Label::new(Some("Con più VLAN l'indirizzo arriva dal DHCP di ciascuna: quelle senza DHCP vengono saltate e segnalate a fine scansione."));
    dhcp_note.set_xalign(0.0);
    dhcp_note.set_wrap(true);
    dhcp_note.add_css_class("caption");
    dhcp_note.add_css_class("dim-label");

    let status_icon = gtk::Image::from_icon_name("netscout-check-circle-fill-symbolic");
    status_icon.add_css_class("success");
    status_icon.set_valign(gtk::Align::Start);
    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    status.set_hexpand(true);
    status.set_selectable(true);
    status.add_css_class("caption");
    let deactivate = gtk::Button::with_label("Disattiva");
    deactivate.add_css_class("flat");
    deactivate.add_css_class("small-button");
    deactivate.set_halign(gtk::Align::Start);
    let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    status_row.append(&status_icon);
    let status_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(STATUS_HEIGHT)
        .child(&status)
        .build();
    status_row.append(&status_scroll);

    let options = gtk::Box::new(gtk::Orientation::Vertical, 6);
    options.append(&title_row);
    options.append(&list_scroll);
    options.append(&tag_entry);
    options.append(&addressing);
    options.append(&address_entry);
    options.append(&dhcp_note);
    options.append(&status_row);
    options.append(&deactivate);

    let container = gtk::Box::new(gtk::Orientation::Vertical, 6);
    container.append(&enable);
    container.append(&options);

    let full_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    full_slot.append(&container);
    let popover_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    popover_slot.set_width_request(280);
    popover_slot.set_margin_top(8);
    popover_slot.set_margin_bottom(8);
    popover_slot.set_margin_start(8);
    popover_slot.set_margin_end(8);
    let popover = gtk::Popover::new();
    popover.set_child(Some(&popover_slot));
    popover.set_position(gtk::PositionType::Right);
    let compact_button = gtk::MenuButton::builder()
        .icon_name("netscout-tag-symbolic")
        .popover(&popover)
        .visible(false)
        .build();
    compact_button.add_css_class("flat");

    VlanWidgets {
        container,
        enable,
        options,
        title,
        all,
        list,
        list_scroll,
        refresh,
        spinner,
        tag_entry,
        addressing,
        address_entry,
        dhcp_note,
        status_icon,
        status,
        status_scroll,
        deactivate,
        full_slot,
        popover_slot,
        compact_button,
    }
}

impl Window {
    pub(super) fn connect_vlan(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.vlan.connect_changed(move || {
            if let Some(this) = weak.upgrade() {
                this.update_vlan_ui();
                this.update_scan_ui();
            }
        });
        let w = &self.w.vlan;
        let weak = Rc::downgrade(self);
        type Handler = Box<dyn Fn(&Rc<Window>)>;
        let guarded = move |f: Handler| {
            let weak = weak.clone();
            move || {
                if let Some(this) = weak.upgrade() {
                    if !this.syncing_vlan.get() {
                        f(&this);
                    }
                }
            }
        };
        let f = guarded(Box::new(|this| {
            let on = this.w.vlan.enable.is_active();
            this.vlan.set_enabled(on);
        }));
        w.enable.connect_toggled(move |_| f());
        let f = guarded(Box::new(|this| this.vlan.toggle_all()));
        w.all.connect_clicked(move |_| f());
        let f = guarded(Box::new(|this| this.vlan.discover()));
        w.refresh.connect_clicked(move |_| f());
        let f = guarded(Box::new(|this| {
            let text = this.w.vlan.tag_entry.text().trim().to_string();
            this.vlan.set_typed_tags(&text);
        }));
        w.tag_entry.connect_changed(move |_| f());
        let f = guarded(Box::new(|this| {
            let manual = this.w.vlan.addressing.active_name().as_deref() == Some("manual");
            this.vlan.set_addressing(if manual {
                Addressing::Manual
            } else {
                Addressing::Dhcp
            });
        }));
        w.addressing.connect_active_name_notify(move |_| f());
        let f = guarded(Box::new(|this| {
            let text = this.w.vlan.address_entry.text().trim().to_string();
            this.vlan.set_address(&text);
        }));
        w.address_entry.connect_changed(move |_| f());
        let f = guarded(Box::new(|this| this.vlan.deactivate()));
        w.deactivate.connect_clicked(move |_| f());
        // Enter adds the tags written, or starts the scan when there are
        // none and from the address, like the target's.
        let weak = Rc::downgrade(self);
        w.tag_entry.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                if this.vlan.typed_tags().is_empty() {
                    this.start_scan();
                } else {
                    this.vlan.add_typed_tags();
                }
            }
        });
        let weak = Rc::downgrade(self);
        w.address_entry.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.start_scan();
            }
        });
    }

    /// The checkboxes of the VLANs heard or ticked. They are made again only
    /// when the tags change, so the one just clicked keeps the focus.
    fn update_vlan_list(&self) {
        let v = &self.vlan;
        let w = &self.w.vlan;
        let tags = v.listed();
        let mut rows = self.vlan_rows.borrow_mut();
        if !rows.iter().map(|(tag, _)| tag).eq(tags.iter()) {
            while let Some(child) = w.list.first_child() {
                w.list.remove(&child);
            }
            *rows = tags
                .iter()
                .map(|&tag| {
                    let text = gtk::Label::new(None);
                    text.set_xalign(0.0);
                    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    let check = gtk::CheckButton::builder().child(&text).build();
                    let (vlan, syncing) = (Rc::downgrade(v), self.syncing_vlan.clone());
                    check.connect_toggled(move |check| {
                        if let Some(vlan) = vlan.upgrade().filter(|_| !syncing.get()) {
                            vlan.toggle(tag, check.is_active());
                        }
                    });
                    w.list.append(&check);
                    (tag, check)
                })
                .collect();
        }
        for (tag, check) in rows.iter() {
            check.set_active(v.is_selected(*tag));
            let label = v.label(*tag);
            let heard = v.heard(*tag).is_some();
            if let Some(text) = check.child().and_downcast::<gtk::Label>() {
                text.set_text(&label);
                if heard {
                    text.remove_css_class("dim-label");
                } else {
                    text.add_css_class("dim-label");
                }
            }
            check.set_tooltip_text(Some(&if heard {
                label
            } else {
                format!("{label}, aggiunta a mano (non sentita in quest'ascolto)")
            }));
        }
        w.list_scroll.set_visible(!rows.is_empty());
    }

    /// Bring the options up to date with the VLAN's state.
    pub(super) fn update_vlan_ui(&self) {
        let v = &self.vlan;
        let w = &self.w.vlan;
        self.syncing_vlan.set(true);

        let available = v.is_available();
        let compact = self.compact.get();
        w.full_slot.set_visible(available && !compact);
        w.compact_button.set_visible(available && compact);
        let slot = if compact { &w.popover_slot } else { &w.full_slot };
        super::move_to(&w.container, slot);
        if !w.compact_button.is_visible() {
            w.compact_button.popdown();
        }
        let parent = v.parent().unwrap_or_else(|| "Questa porta".into());
        w.enable.set_active(v.enabled());
        w.enable.set_tooltip_text(Some(&format!(
            "{parent} può ricevere VLAN taggate: scansiona anche quelle che arrivano sullo stesso cavo"
        )));
        w.options.set_visible(v.enabled());

        let discovered = v.discovered();
        w.title.set_text(if v.is_discovering() && discovered.is_empty() {
            "Ricerca delle VLAN…"
        } else {
            "VLAN sul cavo"
        });
        w.all.set_visible(!discovered.is_empty());
        w.all
            .set_label(if v.all_selected() { "Nessuna" } else { "Tutte" });
        self.update_vlan_list();

        w.spinner.set_visible(v.is_discovering());
        w.spinner.set_tooltip_text(Some(&format!(
            "In ascolto su {} per {LISTEN_SECONDS} secondi",
            v.parent().unwrap_or_default()
        )));
        w.refresh.set_visible(!v.is_discovering());
        if w.tag_entry.text().trim() != v.typed_tags() {
            w.tag_entry.set_text(&v.typed_tags());
        }
        let manual = v.addressing() == Addressing::Manual;
        w.addressing
            .set_active_name(Some(if manual { "manual" } else { "dhcp" }));
        w.addressing.set_visible(v.allows_manual());
        w.address_entry.set_visible(manual);
        w.address_entry.set_placeholder_text(Some(
            &v.suggested_address()
                .unwrap_or_else(|| "172.20.20.250/24".into()),
        ));
        if w.address_entry.text().trim() != v.address() {
            w.address_entry.set_text(&v.address());
        }

        let active = v.active();
        let (text, warning) = if v.is_preparing() {
            let text = match v.preparing_count() {
                _ if manual => "Creazione dell'interfaccia…".to_string(),
                0 | 1 => "Creazione dell'interfaccia e richiesta al DHCP…".to_string(),
                n => format!("Creazione di {n} interfacce e richiesta ai loro DHCP…"),
            };
            (text, false)
        } else if !active.is_empty() {
            let lines: Vec<String> = active
                .iter()
                .map(|a| {
                    format!(
                        "VLAN {} · {}/{}",
                        a.settings.tag, a.ipv4, a.cidr.prefix
                    )
                })
                .collect();
            (lines.join("\n"), false)
        } else if v.is_discovering() {
            let found = match discovered.len() {
                1 => "1 VLAN trovata".to_string(),
                n => format!("{n} VLAN trovate"),
            };
            let text = format!(
                "In ascolto su {} per {LISTEN_SECONDS} secondi: {found} finora.",
                v.parent().unwrap_or_default()
            );
            (text, false)
        } else if let Some(problem) = v
            .typed_problem()
            .or_else(|| v.discovery_problem())
            .or_else(|| v.problem())
        {
            (problem, true)
        } else {
            (
                // One line, like the problem it takes the place of: the list
                // above must not move while it is being ticked.
                "Le interfacce si creano all'avvio.".into(),
                false,
            )
        };
        w.status.set_text(&text);
        if warning {
            w.status.remove_css_class("dim-label");
            w.status.add_css_class("warning");
        } else {
            w.status.remove_css_class("warning");
            w.status.add_css_class("dim-label");
        }
        w.dhcp_note
            .set_visible(!v.allows_manual() && active.is_empty() && !v.is_preparing());
        let up = !active.is_empty() && !v.is_preparing();
        w.status_icon.set_visible(up);
        // A scrolled area has a height of its own: only when it is needed.
        w.status_scroll.set_vscrollbar_policy(if up && active.len() > STATUS_LINES {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::Never
        });
        w.deactivate.set_visible(up);
        let (label, tip) = if active.len() == 1 {
            ("Disattiva", "Rimuovi l'interfaccia VLAN dal computer")
        } else {
            ("Disattiva tutte", "Rimuovi le interfacce VLAN dal computer")
        };
        w.deactivate.set_label(label);
        w.deactivate.set_tooltip_text(Some(tip));
        let names: Vec<&str> = active.iter().map(|a| a.interface.as_str()).collect();
        w.status
            .set_tooltip_text(up.then(|| names.join(", ")).as_deref());

        // The compact button: filled while VLANs are scanned too, orange
        // when something is wrong.
        let b = &w.compact_button;
        b.set_icon_name(if v.is_on() {
            "netscout-tag-fill-symbolic"
        } else {
            "netscout-tag-symbolic"
        });
        let tags = v.tags();
        b.set_tooltip_text(Some(&if v.is_on() && !tags.is_empty() {
            let names: Vec<String> = tags.iter().map(|t| format!("VLAN {t}")).collect();
            format!("Scansiona anche {}", names.join(", "))
        } else {
            "Scansiona anche VLAN taggate".into()
        }));
        for (class, on) in [
            ("accent", v.is_on() && v.problem().is_none()),
            ("warning", v.problem().is_some()),
        ] {
            if on {
                b.add_css_class(class);
            } else {
                b.remove_css_class(class);
            }
        }
        self.syncing_vlan.set(false);
    }
}

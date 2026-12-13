use exitguard_core::{Input, Request, Response};
use std::net::IpAddr;
use std::sync::mpsc::Sender;

pub enum Event {
    Input(Input),
    Resolved {
        service: String,
        ips: Vec<IpAddr>,
    },
    AnchorTick,
    Request(Request, Sender<Response>),
    #[allow(dead_code)]
    CheckNow,
}

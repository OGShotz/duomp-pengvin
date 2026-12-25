//! Linux: Duomp's part on the internet. The mod starts it, tells it what to do on its input and hears from it on its
//! output (see `wire.rs`). It ends when the mod closes the input, so also when the game ends.
#[cfg(target_os = "linux")]
fn main() {
    use std::io::{BufReader, BufWriter, Write};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use duomp::link::{Link, Order, Role};
    use duomp::wire::{FromNet, Saves, ToNet, saves_bytes, status_bytes};

    let Some(token) = std::env::args().nth(1).and_then(|t| u64::from_str_radix(&t, 16).ok()) else {
        eprintln!("Duomp starts this by itself. There is nothing to do with it by hand");
        std::process::exit(2);
    };
    duomp::link::same_game(token);
    let (told, orders) = mpsc::channel();
    std::thread::spawn(move || {
        let mut from = BufReader::new(std::io::stdin());
        while let Ok(m) = ToNet::read(&mut from) {
            if told.send(m).is_err() {
                return;
            }
        }
    });
    let (say, lines) = mpsc::channel::<String>();
    let mut folder = None;
    let role = loop {
        match orders.recv() {
            Ok(ToNet::Keep(at)) => folder = Some(at.into()),
            Ok(ToNet::Host(identity)) => break Role::Host { identity: identity.into() },
            Ok(ToNet::Join(code)) => break Role::Join { code },
            _ => return,
        }
    };
    let link = Link::start_with(role, Arc::new(move |line: &str| { let _ = say.send(line.into()); }), folder);
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut saves_before = saves_bytes(&Saves::default());
    let (mut before, mut looked) = (Vec::new(), Instant::now() - Duration::from_secs(1));
    loop {
        // Woken by what the game sends; what comes from friends waits this long at most.
        let mut next = match orders.recv_timeout(Duration::from_millis(2)) {
            Ok(m) => Some(m),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        while let Some(m) = next.take() {
            match m {
                ToNet::Out(p) => link.send(p),
                ToNet::One(id, p) => link.send_to(id, p),
                ToNet::World(p) => link.send_world(p),
                ToNet::NewCode => link.order(Order::NewCode),
                ToNet::Kick(seat) => link.order(Order::Kick(seat)),
                ToNet::Give(name, save) => link.desk.give(save, name),
                ToNet::Share(Some((host, save))) => link.desk.share(Some(save), &host),
                ToNet::Share(None) => link.desk.share(None, ""),
                ToNet::Cancel => link.desk.cancel(),
                ToNet::Answer(yes) => link.desk.answer(yes),
                ToNet::JoinSave(on) => link.desk.set_join_save(on),
                ToNet::Host(_) | ToNet::Join(_) | ToNet::Keep(_) => {}
            }
            next = orders.try_recv().ok();
        }
        let mut write = || {
            // The status first: a packet of somebody who just came means nothing before that.
            if looked.elapsed() >= Duration::from_millis(20) {
                looked = Instant::now();
                let now = status_bytes(&link.status());
                if now != before {
                    FromNet::status(&mut out, &now)?;
                    before = now;
                }
                let desk = &link.desk;
                let now = saves_bytes(&Saves { offer: desk.offer(), doing: desk.doing(), loading: desk.loading() });
                if now != saves_before {
                    FromNet::saves(&mut out, &now)?;
                    saves_before = now;
                }
                if let Some(text) = desk.news() {
                    FromNet::news(&mut out, &text)?;
                }
            }
            for l in lines.try_iter() {
                FromNet::log(&mut out, &l)?;
            }
            while let Some((from, p)) = link.receive_from() {
                FromNet::packet(&mut out, from, &p)?;
            }
            out.flush()
        };
        if write().is_err() {
            break;
        }
    }
    drop(link);
    std::thread::sleep(Duration::from_millis(300)); // for the goodbye to go out
}

#[cfg(not(target_os = "linux"))]
fn main() {}

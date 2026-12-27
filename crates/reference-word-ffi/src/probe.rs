use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

pub(crate) const DIAGNOSE: i32 = 101;

pub(crate) fn callback(name: &str) -> Option<i32> {
    name.eq_ignore_ascii_case("ScriniumDiagnose")
        .then_some(DIAGNOSE)
}

pub(crate) fn ribbon(id: &str) -> &'static str {
    if id != "Microsoft.Word.Document" {
        return "";
    }

    r#"<customUI xmlns="http://schemas.microsoft.com/office/2006/01/customui">
  <ribbon>
    <tabs>
      <tab id="ScriniumTab" label="Scrinium">
        <group id="ScriniumGroup" label="Scrinium">
          <button id="ScriniumProbe" label="&#x63A5;&#x7D9A;&#x78BA;&#x8A8D;" onAction="ScriniumDiagnose"/>
        </group>
      </tab>
    </tabs>
  </ribbon>
</customUI>"#
}

// Each instance tracks its own lifecycle without retaining host objects.
#[derive(Default)]
pub(crate) struct Probe(AtomicBool);

impl Probe {
    pub(crate) fn connected(&self) -> bool {
        self.0.load(SeqCst)
    }

    pub(crate) fn connect(&self) {
        self.0.store(true, SeqCst);
    }

    pub(crate) fn disconnect(&self) {
        self.0.store(false, SeqCst);
    }
}

#[derive(Default)]
pub(crate) struct Server {
    published: AtomicBool,
    locks: AtomicUsize,
}

impl Server {
    // windows-implement exposes IWeakReferenceSource on every instance.
    // Its weak references can still call into this DLL after the last Release.
    pub(crate) fn publish(&self) {
        self.published.store(true, SeqCst);
    }

    pub(crate) fn lock(&self, acquire: bool) -> bool {
        self.locks
            .try_update(SeqCst, SeqCst, |count| {
                if acquire {
                    count.checked_add(1)
                } else {
                    count.checked_sub(1)
                }
            })
            .is_ok()
    }

    pub(crate) fn can_unload(&self) -> bool {
        !self.published.load(SeqCst) && self.locks.load(SeqCst) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_word_gets_a_ribbon_and_its_callback_resolves_case_insensitively() {
        assert_eq!(ribbon("Microsoft.Excel.Workbook"), "");
        assert_eq!(ribbon(""), "");
        let xml = ribbon("Microsoft.Word.Document");
        assert!(xml.contains(r#"id="ScriniumProbe""#));
        assert!(xml.contains(r#"onAction="ScriniumDiagnose""#));
        assert_eq!(callback("scriniumdiagnose"), Some(101));
        assert_eq!(callback("InsertCitation"), None);
    }

    #[test]
    fn diagnostic_requires_an_active_connection() {
        let probe = Probe::default();
        assert!(!probe.connected());
        probe.connect();
        assert!(probe.connected());
        probe.disconnect();
        assert!(!probe.connected());
        probe.disconnect();
        probe.connect();
        assert!(probe.connected());
    }

    #[test]
    fn published_interfaces_can_leave_weak_references_behind() {
        let server = Server::default();
        assert!(server.can_unload());
        assert!(!server.lock(false));
        server.publish();
        assert!(server.lock(true));
        assert!(server.lock(false));
        assert!(!server.can_unload());
    }
}

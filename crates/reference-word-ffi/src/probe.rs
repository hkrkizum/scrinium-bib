use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

pub(crate) const DIAGNOSE: i32 = 101;

pub(crate) const INSERT: i32 = 102;
pub(crate) const BIBLIOGRAPHY: i32 = 103;
pub(crate) const REFRESH: i32 = 104;
pub(crate) const CORRECT: i32 = 105;

pub(crate) const EDIT: i32 = 106;
pub(crate) const PDF: i32 = 107;

const COMMANDS: [(&str, i32); 7] = [
    ("ScriniumDiagnose", DIAGNOSE),
    ("ScriniumInsert", INSERT),
    ("ScriniumBibliography", BIBLIOGRAPHY),
    ("ScriniumRefresh", REFRESH),
    ("ScriniumCorrect", CORRECT),
    ("ScriniumEdit", EDIT),
    ("ScriniumPdf", PDF),
];

pub(crate) fn callback(name: &str) -> Option<i32> {
    COMMANDS
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, id)| *id)
}

pub(crate) fn supported(id: i32) -> bool {
    COMMANDS.iter().any(|(_, candidate)| *candidate == id)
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
          <button id="ScriniumInsertButton" label="&#24341;&#29992;&#12434;&#25407;&#20837;" onAction="ScriniumInsert"/>
          <button id="ScriniumEditButton" label="&#24341;&#29992;&#12434;&#32232;&#38598;" onAction="ScriniumEdit"/>
          <button id="ScriniumPdfButton" label="&#24341;&#29992;&#12398; PDF &#12434;&#38283;&#12367;" onAction="ScriniumPdf"/>
          <button id="ScriniumBibliographyButton" label="&#25991;&#29486;&#19968;&#35239;&#12434;&#25407;&#20837;" onAction="ScriniumBibliography"/>
          <button id="ScriniumRefreshButton" label="&#25991;&#29486;&#19968;&#35239;&#12434;&#26356;&#26032;&#12539;&#20877;&#30906;&#35469;" onAction="ScriniumRefresh"/>
          <button id="ScriniumCorrectButton" label="&#26360;&#35468;&#12398;&#35330;&#27491;&#12434;&#30906;&#35469;" onAction="ScriniumCorrect"/>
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

#[cfg(test)]
mod ribbon_tests {
    use super::*;

    #[test]
    fn every_word_command_has_one_distinct_dispatch_entry() {
        let xml = ribbon("Microsoft.Word.Document");
        for (name, id) in [
            ("ScriniumInsert", 102),
            ("ScriniumBibliography", 103),
            ("ScriniumRefresh", 104),
            ("ScriniumCorrect", 105),
            ("ScriniumEdit", 106),
            ("ScriniumPdf", 107),
        ] {
            assert_eq!(callback(name), Some(id));
            assert!(supported(id));
            assert_eq!(xml.matches(&format!("onAction=\"{name}\"")).count(), 1);
        }
        assert_eq!(callback("ScriniumDelete"), None);
    }
}

use ../read.nu [read-text read-config]
use std/assert
const GUI = 'crates/scrinium-bib'
const RUNTIME = 'crates/reference-runtime'

def direct [name: string, --required]: nothing -> list<any> {
    let package = read-config $"crates/($name)/Cargo.toml"
    let platform = $package.target? | default {} | values
    [$package ...$platform] | each {|section|
        $section.dependencies? | default {} | items {|key, dep|
            if ($dep | describe | str starts-with record) {
                if not $required or not ($dep.optional? | default false) {
                    $dep.package? | default $key
                }
            } else {
                $key
            }
        }
    } | flatten | compact | uniq | sort
}

def model-build []: nothing -> nothing {
    let package = read-config ($GUI | path join Cargo.toml)
    assert equal $package.lib.path src/domain/mod.rs
    assert equal (direct scrinium-bib --required) [reference-domain]
    for module in [form selection pagination picks] {
        assert ($GUI | path join src domain $"($module).rs" | path exists)
    }
    for row in [
        {name: scrinium-bib, path: src/main.rs}
        {name: scrinium-gpui-probe, path: src/bin/scrinium-gpui-probe.rs}
    ] {
        assert (
            $package.bin
            | any {|item| $item.name == $row.name and $item.path == $row.path }
        )
    }
}

def cargo-boundaries []: nothing -> nothing {
    mut pending = [reference-runtime reference-services]
    mut visited = []
    while ($pending | is-not-empty) {
        let name = $pending | first
        $pending = $pending | skip 1
        if $name in $visited { continue }
        $visited ++= [$name]
        for package in (direct $name) {
            assert ($package not-in [gpui gpui_platform gpui-kit scrinium-bib]) $name
            if ($"crates/($package)/Cargo.toml" | path exists) { $pending ++= [$package] }
        }
    }
    assert not ($GUI | path join src services | path exists)
    assert ('reference-services' in (direct reference-cli))
    assert ('reference-runtime' in (direct scrinium-bib))
    assert ('reference-services' in (direct reference-runtime))
    for dep in (direct scrinium-bib) {
        assert (
            $dep not-in [
                reference-storage
                reqwest
                reference-inference
                reference-word-docx
                reference-import
            ]
        )
    }
    assert ('reference-import' not-in (direct reference-storage))
    for dep in (direct reference-services) {
        assert (
            $dep in [
                reference-application
                reference-domain
                reference-word
                serde
                thiserror
            ]
        )
    }
}

def bylaw-model [file: path]: nothing -> nothing {
    let cfg = read-config $file
    assert equal $cfg.analysis.manifest_path ($GUI | path join Cargo.toml)
    assert equal $cfg.analysis.incomplete deny
    assert ('no-cycles' in $cfg.rule.kind)
    assert equal $cfg.selectors.domain.packages [reference-domain]
    assert equal $cfg.selectors.model.modules ['scrinium_model::**']
    let rule = $cfg.rule | where kind == only-dependencies | first
    assert equal $rule.from model
    assert equal $rule.allowed [model domain]
    assert not $rule.allow_self
    if $file == bylaw.toml {
        assert equal $cfg.analysis.target_kinds [library]
        assert $cfg.analysis.no_default_features
    } else {
        assert equal $cfg.analysis.target_kinds [library binary]
        assert ('library' in $cfg.analysis.features)
    }
}

def modules [selectors: record, name: string]: nothing -> list<any> {
    let entry = $selectors | get --optional $name
    assert ($entry != null) $"Missing selector: ($name)"
    $entry.modules
}

def bylaw-runtime []: nothing -> nothing {
    let cfg = read-config bylaw-runtime.toml
    assert equal $cfg.analysis.manifest_path ($RUNTIME | path join Cargo.toml)
    assert equal $cfg.analysis.target_kinds [library]
    assert equal $cfg.analysis.incomplete deny
    assert equal $cfg.analysis.packages [reference-runtime]
    assert equal $cfg.selectors.storage.packages [reference-storage]
    for layer in [services config contracts policy] {
        assert (
            $"reference_runtime::($layer)::**" in (modules $cfg.selectors $layer)
        )
    }
    assert ($cfg.rule | any {|r|
        $r.kind == forbid-dependencies and $r.from? == config and 'storage' in $r.to
    })
    let rule = $cfg.rule | where id == service-cycles | first
    assert equal $rule.kind no-cycles
    assert equal $rule.scope actual
    let checked = $rule.slices.selector | sort
    assert equal ($rule.within | sort) $checked
    let actual = $checked | each {|name| modules $cfg.selectors $name } | flatten | sort
    let expected = glob ($RUNTIME | path join src services '*.rs') | each {|path|
        let module = $path | path parse | get stem
        if $module != mod { $"reference_runtime::services::($module)::**" }
    } | sort
    assert equal $actual $expected
}

def only []: list<any> -> record {
    let rows = $in
    assert equal ($rows | length) 1 "Expected a unique rule or layer"
    $rows | first
}

def bylaw-desktop []: nothing -> nothing {
    let cfg = read-config bylaw-desktop.toml
    let rules = $cfg.rule | group-by id
    let targets = ($rules.all-screens-use-services | only).to
    assert ('network' in $targets and 'storage' in $targets)
    assert ('reqwest' in $cfg.selectors.network.external_crates)
    assert equal $cfg.selectors.storage.packages [reference-storage]
    let research = 'scrinium_bib::ui::research'
    assert equal $cfg.selectors.research-ui.modules [$"($research)::**"]
    let storage = $rules.research-delegates-persistence | only
    assert equal $storage.kind forbid-dependencies
    assert equal $storage.from research-ui
    assert ('storage' in $storage.to)
    let views = $rules.research-presentations-acyclic | only
    assert equal $views.kind no-cycles
    assert equal $views.grouping slices
    for name in [grid gallery explore] {
        assert ($name in $views.slices.selector and $name in $views.within)
        assert equal (modules $cfg.selectors $name) [$"($research)::($name)::**"]
    }
}

# Acyclicity and unknown targets are checked by qa-tool on every layer.
def layers []: nothing -> nothing {
    let app = (read-config ($GUI | path join mille.toml)).layers | group-by name
    let runtime = (read-config ($RUNTIME | path join mille.toml)).layers
    let domain = $app.desktop-domain | only
    assert equal $domain.external_allow [reference_domain]
    assert equal $domain.allow []
    for name in [
        contracts
        policy
        config
        services
        worker
        operations
        committed
        renderer
        publishing
        batch
        papers
        snapshot
        samples
        pages
        documents
        i18n
        child
        backup
        import
        semantic
        research-service
    ] { assert ($"desktop-($name)" in $runtime.name) }
    for row in $runtime {
        assert ('desktop-ui' not-in $row.allow)
        for name in $row.external_allow { assert ($name not-in [gpui gpui_kit gpui_platform scrinium_bib]) }
        if $row.name in [desktop-contracts desktop-policy] {
            assert ($row.allow | all {|dep| $dep == desktop-contracts })
            for dep in $row.external_allow {
                assert (
                    $dep in [serde reference_domain reference_application] or (
                        $row.name == desktop-contracts and $dep == reference_services
                    )
                )
            }
        }
    }
    let ui = $app.desktop-ui | only
    for dep in [reference_storage reqwest] { assert ($dep not-in $ui.external_allow) }
    assert ('desktop-ui' not-in ($app.desktop-dock | only).allow)
    assert ('desktop-ui' not-in ($app.desktop-window | only).allow)
}

# Negative dependency checks cannot establish anything about a blank file.
def source-text [path: path]: nothing -> string {
    let source = try {
        read-text $path
    } catch {|err| error make --unspanned $"Cannot inspect ($path): ($err.msg)" }
    assert ($source | str trim | is-not-empty) $"Empty source: ($path)"
    $source
}

def production-code []: string -> string {
    str replace --regex '(?s)#\[cfg\(test\)\]\nmod tests.*$' ''
}

def ui-boundaries []: nothing -> nothing {
    let src = $GUI | path join src
    let ui = $src | path join ui
    let repair = source-text ($ui | path join projects repair.rs)
    for blocked in [
        scan::check_project
        store::fingerprint
        Draft::preview_with
        '.targets.insert('
    ] {
        assert ($blocked not-in $repair)
    }
    for source in (glob ($ui | path join '**/*.rs')) {
        let text = source-text $source
        let code = $text | production-code
        for effect in [
            'paper_changed('
            'attachment_changed('
            '::after_edit('
            'updates::refresh('
            'run_with_index('
            'Change::Import('
            'Change::Attachment('
            'Change::Paper('
        ] { assert ($effect not-in $code) $source }
        for dep in ['quarto::citation(' reference_word_docx:: reference_import::] {
            assert ($dep not-in $text) $source
        }
    }
    let publish = $RUNTIME | path join src services publishing
    assert ('struct Registry' in (source-text ($publish | path join destination.rs)))
    assert ('fn publish_with(' in (source-text ($publish | path join projects.rs)))
    let updates = $ui | path join styles updates
    assert ($updates | path join panel.rs | path exists)
    let events = source-text ($updates | path join events.rs)
    assert (
        'style_session.refresh = Some(updates)' in $events and 'AutoRefresh::start' in $events
    )
    for blocked in [changes::subscribe Duration:: '.take()' 'registry.run('] { assert ($blocked not-in $events) }
    let view = source-text ($ui | path join mod.rs)
    assert (
        'this.style_session.refresh.take()' in $view and 'worker.shutdown()' not-in $view
    )
    assert ($view =~ '(?s)close_library\(.*drained\.await.*cx\.quit\(\)')
    let theme = source-text ($src | path join widgets theme.rs)
    assert ('const ACCENT:' in $theme and 'view::' not-in $theme)
    let naming = source-text ($ui | path join naming.rs)
    assert ('table::' not-in $naming and 'fn copy_text(' not-in $naming)
    let quarto = source-text ($RUNTIME | path join src services operations formatting quarto.rs)
    assert ('pub fn copy_text(' in $quarto and 'quarto::citation(' in $quarto)
}

def commands []: nothing -> nothing {
    let tasks = (read-config mise.toml).tasks
    let verify = source-text scripts/qa/external.nu
    assert ('library:verify-model' not-in $tasks.library:check.depends)
    for item in [
        SCRINIUM_TEST_RTEN
        SCRINIUM_RTEN_CANDIDATE
        '--no-tests fail'
        rten_candidate_round_trip
        'package(=reference-runtime)'
        'main verify --product'
        'model-targets --product=$product'
    ] { assert ($item in $verify) }
    assert ($verify =~ '(?s)error make.*cargo nextest')
    assert ('--test architecture' in ($tasks.library:check.run | str join ' '))
    let workflow = source-text .github/workflows/build.yml
    assert equal ($workflow | split row 'mise run -j 1 qa:full' | length) 2
    assert (
        'mise run lint:bylaw' not-in $workflow and 'cargo bylaw check' not-in $workflow
    )
    let script = source-text scripts/qa/architecture.nu
    assert ('exec ./scripts/dev.nu desktop -c' in $script)
    assert (
        'cargo check --locked -p scrinium-bib --no-default-features --lib' in $script
    )
    assert equal ($script | split row 'cargo bylaw check --config bylaw.toml' | length) 2
    for path in [bylaw-desktop.toml bylaw-runtime.toml] {
        assert ($"cargo bylaw check --config ($path)" not-in $script)
    }
    let flake = source-text flake.nix
    assert ('nix/cargo-bylaw.nix' in $flake)
    let shells = $flake | split row 'desktop = pkgs.mkShell'
    assert equal ($shells | length) 2
    assert ('cargoBylaw' in ($shells | last))
    let cross = $shells | first | split row 'cross = pkgs.mkShell'
    assert equal ($cross | length) 2
    assert ('cargoBylaw' not-in ($cross | last))
    assert ('nix/*.nix' in (source-text scripts/dev.nu))
    assert ('target/architecture' not-in (source-text .github/actions/setup/action.yml))
}

def main []: nothing -> nothing {
    let blank = mktemp
    try {
        assert error { source-text $blank }
        'fn main() {}' | save --force $blank
        assert equal (source-text $blank) 'fn main() {}'
    } finally {
        rm $blank
    }
    assert error { source-text $blank }
    assert error { [] | only }
    let duplicate = {id: a}
    assert error { [$duplicate $duplicate] | only }
    assert equal ("fn first() {}\n#[cfg(test)]\nmod tests {\n}" | production-code) "fn first() {}\n"
    assert equal ("#[cfg(test)]\nfn test_only() {}" | production-code) "#[cfg(test)]\nfn test_only() {}"
    assert error { modules {} missing }
    model-build
    cargo-boundaries
    bylaw-model bylaw.toml
    bylaw-model bylaw-desktop.toml
    bylaw-runtime
    bylaw-desktop
    layers
    ui-boundaries
    commands
    print "Desktop and runtime boundaries verified"
}

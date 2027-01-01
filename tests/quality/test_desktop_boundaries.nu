use std/assert
const GUI = 'crates/scrinium-bib'
const RUNTIME = 'crates/reference-runtime'

def direct [name: string, --required]: nothing -> list<any> {
    let package = open $"crates/($name)/Cargo.toml"
    let platform = $package.target? | default {} | values
    [$package ...$platform] | each {|section|
        $section.dependencies? | default {} | transpose name spec | each {|row|
            let dep = $row.spec
            if ($dep | describe | str starts-with 'record') {
                if not $required or not ($dep.optional? | default false) {
                    $dep.package? | default $row.name
                }
            } else {
                $row.name
            }
        }
    } | flatten | uniq | sort
}

def model-build []: nothing -> nothing {
    let package = open ($GUI | path join Cargo.toml)
    assert equal $package.lib.path 'src/domain/mod.rs'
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

def bylaw-model []: nothing -> nothing {
    for file in [bylaw.toml bylaw-desktop.toml] {
        let cfg = open $file
        assert equal $cfg.analysis.manifest_path ($GUI | path join Cargo.toml)
        assert equal $cfg.analysis.incomplete deny
        assert ('no-cycles' in $cfg.rule.kind)
        assert equal $cfg.selectors.model.modules ['scrinium_model::**']
        let rule = $cfg.rule | where kind == 'only-dependencies' | first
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
}

def bylaw-runtime []: nothing -> nothing {
    let cfg = open bylaw-runtime.toml
    assert equal $cfg.analysis.manifest_path ($RUNTIME | path join Cargo.toml)
    assert equal $cfg.analysis.target_kinds [library]
    assert equal $cfg.analysis.incomplete deny
    assert equal $cfg.analysis.packages [reference-runtime]
    for layer in [services config contracts policy] {
        assert (
            $"reference_runtime::($layer)::**" in ($cfg.selectors | get $layer | get modules)
        )
    }
    assert ($cfg.rule | any {|r|
        $r.kind == 'forbid-dependencies' and $r.from? == 'config' and 'storage' in $r.to
    })
    let rule = $cfg.rule | where id == service-cycles | first
    assert equal $rule.kind no-cycles
    assert equal $rule.scope actual
    let checked = $rule.slices.selector | sort
    assert equal ($rule.within | sort) $checked
    let actual = $checked | each {|name| $cfg.selectors | get $name | get modules } | flatten | sort
    let expected = glob ($RUNTIME | path join src services '*.rs') | each {|path|
        let module = $path | path parse | get stem
        if $module != mod { $"reference_runtime::services::($module)::**" }
    } | sort
    assert equal $actual $expected
}

def bylaw-desktop []: nothing -> nothing {
    let cfg = open bylaw-desktop.toml
    let rules = $cfg.rule | group-by id
    let targets = $rules.all-screens-use-services.0.to
    assert ('network' in $targets and 'storage' in $targets)
    assert ('reqwest' in $cfg.selectors.network.external_crates)
    assert ('reference_storage' in $cfg.selectors.storage.external_crates)
    let research = 'scrinium_bib::ui::research'
    assert equal $cfg.selectors.research.modules [$"($research)::**"]
    let storage = $rules.research-delegates-persistence.0
    assert equal $storage.kind forbid-dependencies
    assert equal $storage.from research
    assert ('storage' in $storage.to)
    let views = $rules.research-presentations-acyclic.0
    assert equal $views.kind no-cycles
    assert equal $views.grouping slices
    for name in [grid gallery explore] {
        assert ($name in $views.slices.selector and $name in $views.within)
        assert equal ($cfg.selectors | get $name | get modules) [$"($research)::($name)::**"]
    }
}

# Acyclicity and unknown targets are checked by qa-tool on every layer.
def layers []: nothing -> nothing {
    let app = (open ($GUI | path join mille.toml)).layers | group-by name
    let runtime = (open ($RUNTIME | path join mille.toml)).layers
    assert equal $app.desktop-domain.0.external_allow [reference_domain]
    assert equal $app.desktop-domain.0.allow []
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
    for dep in [reference_storage reqwest] { assert ($dep not-in $app.desktop-ui.0.external_allow) }
    assert ('desktop-ui' not-in $app.desktop-dock.0.allow)
    assert ('desktop-ui' not-in $app.desktop-window.0.allow)
}

def ui-boundaries []: nothing -> nothing {
    let src = $GUI | path join src
    let ui = $src | path join ui
    let repair = open --raw ($ui | path join projects repair.rs)
    for blocked in [
        'scan::check_project'
        'store::fingerprint'
        'Draft::preview_with'
        '.targets.insert('
    ] {
        assert ($blocked not-in $repair)
    }
    for source in (glob ($ui | path join '**/*.rs')) {
        let text = open --raw $source
        let code = $text | split row "#[cfg(test)]\nmod tests" | first
        for effect in [
            'paper_changed('
            'attachment_changed('
            'run_with_index('
            'Change::Import('
            'Change::Attachment('
            'Change::Paper('
        ] { assert ($effect not-in $code) $source }
        for dep in ['quarto::citation(' 'reference_word_docx::' 'reference_import::'] {
            assert ($dep not-in $text) $source
        }
    }
    let publish = $RUNTIME | path join src services publishing
    assert ('struct Registry' in (open --raw ($publish | path join destination.rs)))
    assert ('fn publish_with(' in (open --raw ($publish | path join projects.rs)))
    let updates = $ui | path join styles updates
    assert ($updates | path join panel.rs | path exists)
    let events = open --raw ($updates | path join events.rs)
    assert (
        'style_session.refresh = Some(updates)' in $events and 'AutoRefresh::start' in $events
    )
    for blocked in ['changes::subscribe' 'Duration::' '.take()' 'registry.run('] { assert ($blocked not-in $events) }
    let view = open --raw ($ui | path join mod.rs)
    assert (
        'this.style_session.refresh.take()' in $view and 'worker.shutdown()' not-in $view
    )
    assert ($view =~ '(?s)close_library\(.*drained\.await.*cx\.quit\(\)')
    let theme = open --raw ($src | path join widgets theme.rs)
    assert ('const ACCENT:' in $theme and 'view::' not-in $theme)
    let naming = open --raw ($ui | path join naming.rs)
    assert ('table::' not-in $naming and 'fn copy_text(' not-in $naming)
    let quarto = open --raw ($RUNTIME | path join src services operations formatting quarto.rs)
    assert ('pub fn copy_text(' in $quarto and 'quarto::citation(' in $quarto)
}

def commands []: nothing -> nothing {
    let tasks = (open mise.toml).tasks
    let verify = $tasks.library:verify-model.run
    assert ('library:verify-model' not-in $tasks.library:check.depends)
    for item in [
        SCRINIUM_TEST_RTEN
        SCRINIUM_RTEN_CANDIDATE
        '--no-tests fail'
        rten_candidate_round_trip
        $"--manifest-path ($RUNTIME)/Cargo.toml --lib"
    ] { assert ($item in $verify) }
    assert ($verify =~ '(?s)error make.*cargo nextest')
    assert ('--test architecture' in ($tasks.library:check.run | str join ' '))
    let workflow = open --raw .github/workflows/build.yml
    assert equal ($workflow | split row 'mise run -j 1 qa:full' | length) 2
    assert (
        'mise run lint:bylaw' not-in $workflow and 'cargo bylaw check' not-in $workflow
    )
    let script = open --raw scripts/qa/architecture.nu
    assert ('exec ./scripts/dev.nu desktop -c' in $script)
    for path in [bylaw.toml bylaw-desktop.toml bylaw-runtime.toml] {
        assert equal ($script | split row $"cargo bylaw check --config ($path)" | length) 2
    }
    let flake = open --raw flake.nix
    assert ('nix/cargo-bylaw.nix' in $flake)
    let shells = $flake | split row 'desktop = pkgs.mkShell'
    assert ('cargoBylaw' in $shells.1)
    assert ('cargoBylaw' not-in ($shells.0 | split row 'cross = pkgs.mkShell' | get 1))
    assert ('nix/*.nix' in (open --raw scripts/dev.nu))
    assert ('target/architecture' not-in (open --raw .github/actions/setup/action.yml))
}

def main []: nothing -> nothing {
    model-build
    cargo-boundaries
    bylaw-model
    bylaw-runtime
    bylaw-desktop
    layers
    ui-boundaries
    commands
    print "Desktop and runtime boundaries verified"
}

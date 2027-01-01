# Include renamed, build-time, test-only and platform-specific dependencies.
export def check-dependencies [name: string, manifest: record]: nothing -> nothing {
    let sections = [$manifest] | append ($manifest.target? | default {} | values)
    for section in $sections {
        for key in [dependencies dev-dependencies build-dependencies] {
            for dependency in (
                $section
                | get --optional $key
                | default {}
                | transpose key spec
            ) {
                let spec = if ($dependency.spec | describe) == string { {} } else { $dependency.spec }
                let package = $spec.package? | default $dependency.key
                let path = $spec.path?
                if ($name == scrinium-e2e and ($path != null or $package =~ '^(reference-|scrinium-|gpui)')) or ($name != scrinium-e2e and ($package == scrinium-e2e or ($path != null and ($path | path basename) == scrinium-e2e))) {
                    error make --unspanned $"Test boundary violated: ($name) -> ($package)"
                }
            }
        }
    }
}

# The archive and installer may include only the desktop application.
export def check-package [package: record, installer: string]: nothing -> nothing {
    let files = $installer | lines | str trim | where { $in =~ '(?i)^file\s' }
    if $package.binaries != [scrinium-bib] or $files != ['File "/oname=$0" "target/dist-stage/scrinium-bib.exe"'] {
        error make --unspanned "Unexpected distribution input"
    }
}

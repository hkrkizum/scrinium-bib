use std/assert

def entries [content: string]: nothing -> list<any> {
    let rows = $content | lines | compact --empty | each {|row|
        match ($row | split row --number 2 "\t") {
            [$key $text] if $key != '' and ($text | str trim | is-not-empty) => {
                {
                    key: $key
                    text: $text
                    tokens: ($text | parse --regex '(?<token>\{[a-z]+\})' | get --optional token | default [] | sort)
                }
            }
            _ => { error make --unspanned "Missing translation" }
        }
    }
    assert ($rows | is-not-empty)
    assert equal ($rows | get key | uniq) $rows.key
    $rows
}

def check-pair [source: string, target: string]: nothing -> nothing {
    let original = entries $source
    let english = entries $target
    assert equal $original.key $english.key
    for pair in ($original | zip $english) {
        let source_row = $pair | first
        let row = $pair | last
        if $row.key != prefs-lang-ja {
            assert ($row.text !~ '[\u3040-\u30ff\u4e00-\u9fff]') $row.key
        }
        assert equal $source_row.tokens $row.tokens $row.key
    }
}

def catalogs []: nothing -> nothing {
    let locale = 'crates/reference-runtime/src/locale'
    let pairs = glob ($locale | path join '**/*ja.tsv') | each {|path|
        {source: $path, target: ($path | str replace --regex ja\.tsv$ en.tsv)}
    } | append {
        source: crates/reference-domain/src/fields-ja.tsv
        target: ((pwd) | path join $locale fields-en.tsv)
    }
    assert equal ($pairs.target | sort) (glob ($locale | path join '**/*en.tsv') | sort)
    for pair in $pairs {
        try {
            check-pair (open --raw $pair.source) (open --raw $pair.target)
        } catch {|err| error make --unspanned $"($pair.target): ($err.msg)" }
    }
}

def main []: nothing -> nothing {
    assert error { entries "same\tone\nsame\ttwo" }
    assert error { entries "empty\t " }
    assert error { entries malformed }
    assert error { entries "key\tvalid\n \n" }
    assert equal (entries "a\tone\n\nb\ttwo").key [a b]
    assert error { entries "\ttext" }
    assert equal (entries "key\ttext\tmore" | first).text "text\tmore"
    assert error { check-pair "a\ta\nb\tb" "b\tb\na\ta" }
    assert error { check-pair "key\t{name} {name}" "key\t{name}" }
    assert error { check-pair "key\ttext" "key\t\u{3042}" }
    check-pair "prefs-lang-ja\tfirst\nk\t{first} {last}" "prefs-lang-ja\t\u{3042}\nk\t{last} {first}"
    catalogs
    print "Desktop locale catalogs verified"
}

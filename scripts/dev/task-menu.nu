def menu-items []: nothing -> table {
    let groups = {
        "Quality Assurance": [
            check
            qa:plan
            qa:fast
            qa:test
            qa:e2e
            qa:full
            qa:external
            QA-fix
            format
            fmt
            lint
            lint:yomiyasu
            deny
            audit
        ]
        Development: [
            PR
            build
            build:linux
            build:windows
            test
            perf:library
        ]
        Setup: [welcome setup setup:desktop setup:hooks]
        Desktop: [
            library
            library:build
            library:build:linux
            library:build:windows
            library:check
            gpu:gpui
            gpu:check
            gpu:info
            gpu:wayland
            gpu:x11
        ]
    }
    let tasks = try {
        mise tasks ls --local --json | from json | where name != default | select name description
    } catch {|err|
        error make --unspanned $"Cannot list tasks: ($err.msg)"
    }
    let known = $groups | values | flatten
    let other = $tasks.name | where $it not-in $known
    $groups
    | insert Other $other
    | items {|group, names|
        $names | each {|name|
            $tasks | where name == $name | insert group $group
        } | flatten
    }
    | flatten
}

def fit-line [text: string, width: int]: nothing -> string {
    if $width == 0 or ($text | str length --grapheme-clusters) <= $width { return $text }
    if $width < 4 { return ($text | str substring --grapheme-clusters 0..<$width) }
    $"($text | str substring --grapheme-clusters 0..<($width - 3))..."
}

def render-menu [tasks: table, selected: int]: nothing -> string {
    let accent = ansi {fg: "#7AA2F7" attr: b}
    let reset = ansi reset
    let size = term size
    let width = if $selected < 0 { 0 } else { ([2 $size.columns] | math max) - 1 }
    let count = $tasks | length
    # The full menu has two rows per group plus the title and two footer rows.
    let full_height = $count + 2 * ($tasks.group | uniq | length) + 3
    let compact = $selected >= 0 and $size.rows < $full_height
    let name_width = ($tasks.name | str length | math max) + 2
    mut rows = []
    mut cursor = 0
    mut group = ""
    for task in ($tasks | enumerate) {
        let item = $task.item
        if $item.group != $group {
            $group = $item.group
            if not $compact { $rows ++= [""] }
            $rows ++= [$"($accent)(fit-line $'  ($group)' $width)($reset)"]
        }
        let active = $task.index == $selected
        if $active { $cursor = ($rows | length) }
        let marker = if $active { "> " } else { "  " }
        let label = $item.name | fill --width $name_width
        let line = fit-line $"  ($marker)($label)($item.description)" $width
        $rows ++= [
            (if $active { $"($accent)($line)($reset)" } else { $line })
        ]
    }
    let help = "Up/Down Move   / Search   Enter Run   Esc Cancel"
    mut title = "[ scrinium-bib ]  Select a task"
    if $compact {
        # Keep the selected row visible when even the compact list needs to scroll.
        let available = if $size.rows > 1 { $size.rows - 1 } else { 1 }
        let last_start = ($rows | length) - $available
        let centered = $cursor - ($available // 2)
        let start = [
            0
            ([$centered $last_start] | math min)
        ] | math max
        $rows = $rows | skip $start | take $available
        let position = $"[ scrinium-bib ]  ($selected + 1)/($count)"
        let hint = $"($position)   ($help)"
        $title = if ($hint | str length) <= $width { $hint } else { $"($position)   ↑↓  /  Enter  Esc" }
    } else if $selected >= 0 {
        $rows ++= [
            ""
            (fit-line $"  ($help)" $width)
        ]
    }
    if $selected < 0 or $size.rows > 1 {
        $rows = $rows | prepend $"($accent)(fit-line $title $width)($reset)"
    }
    let menu = $rows | str join (char nl)
    if $selected < 0 or ($env.NO_COLOR? | is-not-empty) {
        $menu | ansi strip
    } else {
        $menu
    }
}

def select-task [tasks: table]: nothing -> oneof<record, nothing> {
    let count = $tasks | length
    mut selected = 0
    loop {
        let menu = render-menu $tasks $selected
        let height = ($menu | lines | length) - 1
        print --no-newline $menu
        let key: record = input listen --types [key resize]
        let up = if $height > 0 { ansi --escape $"($height)A" } else { "" }
        print --no-newline $"\r($up)(ansi clear_screen_from_cursor_to_end)"
        if $key.type == resize { continue }
        match $key.code {
            "up" | "k" => { $selected = ($selected - 1) mod $count }
            "down" | "j" => { $selected = ($selected + 1) mod $count }
            "enter" => { return ($tasks | get --optional $selected) }
            "/" => {
                return (
                    $tasks
                    | input list --fuzzy --no-separator --display name "Select a task"
                )
            }
            "esc" | "q" => { return }
            "c" if ($key.modifiers | is-not-empty) => { return }
        }
    }
}

def main []: nothing -> nothing {
    let tasks = menu-items
    if ($tasks | is-empty) { return }
    if not (is-terminal --stdin) or not (is-terminal --stdout) or $env.TERM? == dumb {
        print (render-menu $tasks (-1))
        return
    }

    let task = select-task $tasks
    if $task != null { exec mise run $task.name }
}

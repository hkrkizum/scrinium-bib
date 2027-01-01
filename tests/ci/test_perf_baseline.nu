use std/assert
use ../../scripts/ci/collect-performance.nu retrieve

def main []: nothing -> nothing {
    let tmp = mktemp --directory | str trim
    let cwd = $env.PWD
    try {
        cd $tmp
        let gh = {|request| match $request {
            [api, 'repos/hkrkizum/scrinium-bib/actions/runs/37'] => '{"id":37}'
            [run, view, '37', '--repo', 'hkrkizum/scrinium-bib', '--log'] => 'PERF_RESULT {"suite":"standard"}'
            _ => { error make --unspanned "Unexpected gh request" }
        } }
        retrieve 37 $gh
        assert equal (open 37.json).id 37
        assert equal (open --raw 37.log) 'PERF_RESULT {"suite":"standard"}'
        assert error { retrieve 0 $gh }
        assert error { retrieve 37 $gh }
    } finally {
        cd $cwd
        rm --recursive $tmp
    }
    print "Offline performance retrieval verified"
}

#define RUST_G world.GetConfig("env", "RUST_G")
#include "rust_g.dm"

/world/New()
    for(var/func in typesof(/test/proc))
        log << "[func] [copytext("------------------------------------------------------------------------", length("[func]"))]"
        // A call by proc path can return at the first sleep and start shutdown too early.
        var/proc_name = copytext("[func]", length("/test/proc/") + 1)
        call(new /test, proc_name)()
    if(stop_rustg())
        del src

/proc/stop_rustg()
    var/status = rustg_shutdown_wait()
    if(status != RUSTG_SHUTDOWN_OK)
        world.log << "runtime error: rust-g shutdown returned [status]"
    return status == RUSTG_SHUTDOWN_OK || status == RUSTG_SHUTDOWN_PANICKED

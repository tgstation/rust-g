#define RUST_G world.GetConfig("env", "RUST_G")
#include "rust_g.dm"

/world/New()
    for(var/func in typesof(/test/proc))
        log << "[func] [copytext("------------------------------------------------------------------------", length("[func]"))]"
        // A call by proc path can return at the first sleep and start shutdown too early.
        var/proc_name = copytext("[func]", length("/test/proc/") + 1)
        call(new /test, proc_name)()
    del src

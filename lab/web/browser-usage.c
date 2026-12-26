// Local macOS diagnostics only. Never enumerate the host. Pass distinct PIDs
// from a dedicated browser's SystemInfo.getProcessInfo, including its root.
// clang -O2 -Wall -Wextra lab/web/browser-usage.c -o .lab/browser-usage && .lab/browser-usage PID
// ...
#include <errno.h>
#include <inttypes.h>
#include <libproc.h>
#include <limits.h>
#include <mach/mach_time.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static mach_timebase_info_data_t scale;

static uint64_t ns(uint64_t mach_ticks) {
    return (uint64_t)((__uint128_t)mach_ticks * scale.numer / scale.denom);
}

static int identity(int pid, struct proc_bsdinfo *b) {
    errno = 0;
    if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, b, sizeof(*b)) != (int)sizeof(*b))
        return errno ? errno : ESRCH;
    if (b->pbi_pid != (uint32_t)pid || b->pbi_uid != geteuid() || b->pbi_ruid != getuid())
        return EPERM;
    return 0;
}

static int sample(int pid) {
    struct proc_bsdinfo a, b;
    int error = identity(pid, &a);
    if (error)
        return error;
    struct rusage_info_v6 r = {0};
    int version = RUSAGE_INFO_V6;
    if (proc_pid_rusage(pid, version, (rusage_info_t *)&r) != 0) {
        if (errno != EINVAL && errno != ENOTSUP)
            return errno ? errno : EIO;
        // V0 is the common prefix and supports everything here except energy.
        version = RUSAGE_INFO_V0;
        if (proc_pid_rusage(pid, version, (rusage_info_t *)&r) != 0)
            return errno ? errno : EIO;
    }
    const uint64_t sampled = ns(mach_absolute_time()) / 1000;
    error = identity(pid, &b);
    if (error)
        return error;
    if (!r.ri_proc_start_abstime || r.ri_proc_exit_abstime || a.pbi_ppid != b.pbi_ppid ||
        a.pbi_start_tvsec != b.pbi_start_tvsec || a.pbi_start_tvusec != b.pbi_start_tvusec)
        return ESRCH;

    // Both CPU fields are in Mach time units. The start token is opaque.
    // Exclude ri_child_*, P-core subsets and billed/serviced energy.
    printf(",\"ppid\":%" PRIu32 ",\"version\":%d,\"startTicks\":\"%" PRIu64 "\""
           ",\"uptimeUs\":%" PRIu64 ",\"userNs\":%" PRIu64 ",\"systemNs\":%" PRIu64
           ",\"interruptWakeups\":%" PRIu64 ",\"footprintBytes\":%" PRIu64 ",\"energyNJ\":",
           a.pbi_ppid, version, r.ri_proc_start_abstime, sampled, ns(r.ri_user_time),
           ns(r.ri_system_time), r.ri_interrupt_wkups, r.ri_phys_footprint);
    // Treat all-zero lifetime readings across the run as unverified support.
    if (version == RUSAGE_INFO_V6)
        printf("%" PRIu64, r.ri_energy_nj);
    else
        fputs("null", stdout);
    return 0;
}

int main(int argc, char **argv) {
    int pids[256];
    if (argc < 2 || argc > 257)
        return 2;
    for (int i = 0; i < argc - 1; i++) {
        char *end;
        const char *s = argv[i + 1];
        errno = 0;
        long n = strtol(s, &end, 10);
        if (errno || *s < '1' || *s > '9' || *end || n > INT_MAX)
            return 2;
        for (int j = 0; j < i; j++)
            if (pids[j] == n)
                return 2;
        pids[i] = (int)n;
    }
    if (mach_timebase_info(&scale) || !scale.numer || !scale.denom)
        return 1;
    putchar('[');
    for (int i = 0; i < argc - 1; i++) {
        printf("%s{\"pid\":%d", i ? "," : "", pids[i]);
        int error = sample(pids[i]);
        if (error)
            printf(",\"error\":%d", error);
        putchar('}');
    }
    puts("]");
    return ferror(stdout) ? 1 : 0;
}

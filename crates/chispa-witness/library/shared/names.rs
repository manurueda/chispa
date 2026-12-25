//! The functions of the system that nobody has to watch, and why.
//!
//! What is neither here nor among those that we watch is unknown to us. If a program calls one of those, we say so,
//! and whoever reads the log cannot believe that they know all that the program looked at. So a function that is
//! missing here costs work, and one that should not be here costs a wrong answer.

use super::hash::hash;

/// Each reason, and the names that it is good for.
pub const HARMLESS: &[(&str, &str)] = &[
    (
        "they only work with the memory of the program",
        "memcpy memmove memset memcmp memchr memrchr memmem memccpy mempcpy memset_s memset_pattern4 memset_pattern8 \
         memset_pattern16 bcmp bcopy bzero __bzero timingsafe_bcmp swab strlen strnlen strcpy strncpy stpcpy stpncpy \
         strlcpy strcat strncat strlcat strcmp strncmp strcasecmp strncasecmp strcasecmp_l strncasecmp_l strcoll \
         strcoll_l strxfrm strxfrm_l strchr strrchr strchrnul index rindex strstr strnstr strcasestr strpbrk strspn \
         strcspn strtok strtok_r strsep strdup strndup strmode strerror strerror_r strsignal __memcpy_chk \
         __memmove_chk __memset_chk __memccpy_chk __strcpy_chk __strncpy_chk __stpcpy_chk __stpncpy_chk __strcat_chk \
         __strncat_chk __strlcpy_chk __strlcat_chk __sprintf_chk __snprintf_chk __vsprintf_chk __vsnprintf_chk \
         __stack_chk_guard __stack_chk_fail __chkstk_darwin __error malloc calloc realloc reallocf free valloc \
         aligned_alloc posix_memalign alloca mmap munmap mprotect madvise posix_madvise msync mlock munlock mlockall \
         munlockall mincore minherit __mmap __munmap vm_page_size vm_page_mask vm_page_shift getpagesize vm_allocate \
         vm_deallocate vm_protect vm_map vm_copy vm_remap mach_vm_allocate mach_vm_deallocate mach_vm_protect \
         mach_vm_map mach_vm_remap mach_vm_region mach_vm_region_recurse vm_region_64 vm_region_recurse_64 \
         mach_make_memory_entry_64 qsort qsort_r qsort_b heapsort mergesort bsearch bsearch_b tsearch tfind tdelete \
         twalk lsearch lfind hcreate hdestroy hsearch insque remque getopt optarg optind \
         opterr optopt optreset getsubopt basename dirname basename_r dirname_r fnmatch regcomp regexec regfree \
         regerror regncomp regnexec crypt setkey encrypt iconv iconv_open iconv_close libiconv libiconv_open \
         libiconv_close uuid_unparse uuid_unparse_lower uuid_unparse_upper uuid_parse uuid_copy uuid_compare \
         uuid_clear uuid_is_null a64l l64a ecvt fcvt gcvt notify_is_valid_token",
    ),
    (
        "they turn text into numbers and numbers into text",
        "atoi atol atoll atof strtol strtoll strtoul strtoull strtoq strtouq strtoimax strtoumax strtonum strtof \
         strtod strtold strtol_l strtoll_l strtoul_l strtoull_l strtof_l strtod_l strtold_l wcstol wcstoll wcstoul \
         wcstoull wcstof wcstod wcstold sprintf snprintf vsprintf vsnprintf asprintf vasprintf sscanf vsscanf \
         snprintf_l vsnprintf_l asprintf_l vasprintf_l sscanf_l vsscanf_l swprintf vswprintf swscanf inet_pton \
         inet_ntop inet_addr inet_aton inet_ntoa inet_network inet_makeaddr inet_lnaof inet_netof htons htonl ntohs \
         ntohl ether_aton ether_ntoa gai_strerror hstrerror h_errno in6addr_any in6addr_loopback mach_error_string \
         mach_error sys_siglist sys_signame sys_errlist sys_nerr sysctlnametomib",
    ),
    (
        "they are arithmetic",
        "abs labs llabs div ldiv lldiv ffs ffsl ffsll fls flsl flsll __udivti3 __umodti3 __divti3 __modti3 __multi3 \
         __floattidf __floattisf __floatuntidf __floatuntisf __fixdfti __fixsfti __fixunsdfti __fixunssfti __muldc3 \
         __mulsc3 __divdc3 __divsc3 __powidf2 __powisf2 __extendhfsf2 __truncdfhf2 __truncsfhf2 __isPlatformVersionAtLeast \
         __isOSVersionAtLeast _availability_version_check __fpclassifyd __fpclassifyf __isnand __isnanf __isfinited \
         __isfinitef __isinfd __isinff __isnormald __isnormalf __signbitd __signbitf __exp10 __exp10f __sincos_stret \
         __sincosf_stret __sincospi_stret __sincospif_stret __cospi __cospif __sinpi __sinpif __tanpi __tanpif acos \
         acosf acosl acosh acoshf acoshl asin asinf asinl asinh asinhf asinhl atan atanf atanl atan2 atan2f atan2l \
         atanh atanhf atanhl cbrt cbrtf cbrtl ceil ceilf ceill copysign copysignf copysignl cos cosf cosl cosh coshf \
         coshl erf erff erfl erfc erfcf erfcl exp expf expl exp2 exp2f exp2l expm1 expm1f expm1l fabs fabsf fabsl \
         fdim fdimf fdiml floor floorf floorl fma fmaf fmal fmax fmaxf fmaxl fmin fminf fminl fmod fmodf fmodl frexp \
         frexpf frexpl hypot hypotf hypotl ilogb ilogbf ilogbl j0 j1 jn y0 y1 yn ldexp ldexpf ldexpl lgamma lgammaf \
         lgammal lgamma_r lgammaf_r lgammal_r llrint llrintf llrintl llround llroundf llroundl log logf logl log10 \
         log10f log10l log1p log1pf log1pl log2 log2f log2l logb logbf logbl lrint lrintf lrintl lround lroundf \
         lroundl modf modff modfl nan nanf nanl nearbyint nearbyintf nearbyintl nextafter nextafterf nextafterl \
         nexttoward nexttowardf nexttowardl pow powf powl remainder remainderf remainderl remquo remquof remquol rint \
         rintf rintl round roundf roundl scalb scalbn scalbnf scalbnl scalbln scalblnf scalblnl signgam significand \
         sin sinf sinl sinh sinhf sinhl sqrt sqrtf sqrtl tan tanf tanl tanh tanhf tanhl tgamma tgammaf tgammal trunc \
         truncf truncl cabs cabsf cabsl cacos cacosh carg cargf casin casinh catan catanh ccos ccosf ccosh cexp cexpf \
         cimag clog clogf conj conjf cpow cpowf cproj creal csin csinf csinh csqrt csqrtf ctan ctanh fegetenv \
         fesetenv feholdexcept feupdateenv fegetround fesetround feclearexcept feraiseexcept fetestexcept \
         fegetexceptflag fesetexceptflag _FE_DFL_ENV",
    ),
    (
        "they are about letters, in the language that somebody has chosen before",
        "__maskrune __maskrune_l __toupper __toupper_l __tolower __tolower_l toupper tolower ___toupper ___toupper_l \
         ___tolower ___tolower_l ___runetype ___runetype_l _DefaultRuneLocale _CurrentRuneLocale __mb_cur_max \
         ___mb_cur_max ___mb_cur_max_l isalnum isalpha isascii isblank iscntrl isdigit isgraph islower isprint \
         ispunct isspace isupper isxdigit iswalnum iswalpha iswcntrl iswctype iswdigit iswgraph iswlower iswprint \
         iswpunct iswspace iswupper iswxdigit iswctype_l towlower towupper towlower_l towupper_l towctrans wctrans \
         wctype wctype_l btowc wctob mblen mbrlen mbrlen_l mbrtowc mbrtowc_l mbsinit mbsinit_l mbsnrtowcs \
         mbsnrtowcs_l mbsrtowcs mbsrtowcs_l mbstowcs mbstowcs_l mbtowc mbtowc_l wcrtomb wcrtomb_l wcsnrtombs \
         wcsnrtombs_l wcsrtombs wcsrtombs_l wcstombs wcstombs_l wctomb wctomb_l wcwidth wcswidth wcslen wcsnlen \
         wcscpy wcsncpy wcslcpy wcscat wcsncat wcslcat wcscmp wcsncmp wcscasecmp wcsncasecmp wcscoll wcscoll_l \
         wcsxfrm wcsxfrm_l wcschr wcsrchr wcsstr wcspbrk wcsspn wcscspn wcstok wcsdup wmemchr \
         wmemcmp wmemcpy wmemmove wmemset nl_langinfo nl_langinfo_l localeconv localeconv_l uselocale freelocale \
         duplocale querylocale catgets catclose",
    ),
    (
        "they work with files that are open, and we saw how each one was opened",
        "close close$NOCANCEL read read$NOCANCEL write write$NOCANCEL readv readv$NOCANCEL writev writev$NOCANCEL \
         pread pread$NOCANCEL pwrite pwrite$NOCANCEL preadv preadv$NOCANCEL pwritev pwritev$NOCANCEL lseek dup dup2 \
         pipe pipe2 ftruncate fsync fsync$NOCANCEL fdatasync sync sendfile isatty poll poll$NOCANCEL select \
         select$NOCANCEL select$DARWIN_EXTSN pselect pselect$DARWIN_EXTSN __darwin_check_fd_set_overflow kqueue \
         kevent kevent64 kevent_qos aio_read aio_write aio_error aio_return aio_suspend aio_cancel aio_fsync \
         lio_listio fcopyfile copyfile_state_alloc copyfile_state_free copyfile_state_get copyfile_state_set readdir \
         readdir_r closedir rewinddir seekdir telldir dirfd alphasort getdtablesize fclose fcloseall fdopen \
         fdopen$DARWIN_EXTSN fflush fpurge fileno fileno_unlocked feof feof_unlocked ferror ferror_unlocked clearerr \
         clearerr_unlocked fread fread_unlocked fwrite fwrite_unlocked fgetc fgets fgetln fgetwc fgetwln fgetws fputc \
         fputs fputs_unlocked fputwc fputws getc getc_unlocked getchar getchar_unlocked getwc getwchar gets getline \
         getdelim getw putc putc_unlocked putchar putchar_unlocked putwc putwchar puts putw ungetc ungetwc fseek \
         fseeko ftell ftello rewind fgetpos fsetpos setbuf setbuffer setlinebuf setvbuf printf fprintf vprintf \
         vfprintf dprintf vdprintf wprintf fwprintf vwprintf vfwprintf printf_l fprintf_l vprintf_l vfprintf_l scanf \
         fscanf vscanf vfscanf scanf_l fscanf_l wscanf fwscanf fwide flockfile ftrylockfile funlockfile fmemopen \
         open_memstream funopen fropen fwopen __srget __swbuf __svfscanf __stdinp __stdoutp __stderrp perror psignal \
         __printf_chk __fprintf_chk __vprintf_chk __vfprintf_chk",
    ),
    ("they make a file without a name in the temporary directory, which goes away by itself", "tmpfile"),
    (
        "which kind of disk a file is in, and how much room is left there, which changes all the time",
        "fstatfs fstatfs64 fstatvfs fpathconf",
    ),
    (
        "they work with connections that are open, and we saw how each one was made",
        "accept accept$NOCANCEL listen getsockname getpeername getsockopt setsockopt shutdown send recv \
         recvfrom recvfrom$NOCANCEL recvmsg recvmsg$NOCANCEL socketpair sockatmark getpeereid freeaddrinfo \
         freeifaddrs",
    ),
    (
        "locks: they make people wait, and how long something takes is not an answer",
        "flock flock$NOCANCEL lockf lockf$NOCANCEL",
    ),
    (
        "terminals: the standard streams belong to whoever starts the program",
        "tcgetattr tcsetattr tcgetpgrp tcsetpgrp tcgetsid tcdrain tcflow tcflush tcsendbreak cfmakeraw cfgetispeed \
         cfgetospeed cfsetispeed cfsetospeed cfsetspeed ttyname ttyname_r ctermid ctermid_r ttyslot",
    ),
    (
        "threads, locks between them and signals of the program to itself",
        "sched_yield sched_get_priority_max sched_get_priority_min swtch_pri thread_switch thread_info \
         thread_policy_set thread_policy_get thread_suspend thread_resume thread_get_state thread_set_state \
         mach_thread_self mach_task_self mach_task_self_ mach_host_self mach_port_deallocate mach_port_allocate \
         mach_port_insert_right mach_port_mod_refs mach_port_destroy task_info task_threads bootstrap_port \
         semaphore_create semaphore_destroy semaphore_signal semaphore_signal_all semaphore_wait \
         semaphore_timedwait __ulock_wait __ulock_wait2 __ulock_wake os_unfair_lock_lock os_unfair_lock_trylock \
         os_unfair_lock_unlock os_unfair_lock_assert_owner os_unfair_lock_assert_not_owner \
         os_unfair_lock_lock_with_options os_unfair_lock_lock_with_flags os_sync_wait_on_address \
         os_sync_wait_on_address_with_timeout os_sync_wait_on_address_with_deadline os_sync_wake_by_address_any \
         os_sync_wake_by_address_all os_retain os_release OSMemoryBarrier OSAtomicAdd32 OSAtomicAdd32Barrier \
         OSAtomicAdd64 OSAtomicAdd64Barrier OSAtomicAnd32 OSAtomicOr32 OSAtomicIncrement32 \
         OSAtomicIncrement32Barrier OSAtomicDecrement32 OSAtomicDecrement32Barrier OSAtomicCompareAndSwap32 \
         OSAtomicCompareAndSwap32Barrier OSAtomicCompareAndSwap64 OSAtomicCompareAndSwap64Barrier \
         OSAtomicCompareAndSwapPtr OSAtomicCompareAndSwapPtrBarrier OSSpinLockLock OSSpinLockTry OSSpinLockUnlock \
         voucher_adopt raise signal bsd_signal sigaction sigprocmask sigaltstack sigwait sigpending sigsuspend \
         sigsuspend$NOCANCEL siginterrupt sigemptyset sigfillset sigaddset sigdelset sigismember sighold sigrelse \
         sigignore sigpause sigset sigsetjmp siglongjmp setjmp longjmp _setjmp _longjmp longjmperror getcontext \
         setcontext makecontext swapcontext _tlv_bootstrap _tlv_atexit _tlv_exit",
    ),
    (
        "how the program ends, and how it finds out what is wrong with itself",
        "exit _exit _Exit atexit atexit_b on_exit quick_exit at_quick_exit abort abort_report_np __abort __assert_rtn \
         __eprintf err errc errx verr verrc verrx warn warnc warnx vwarn vwarnc vwarnx err_set_exit err_set_file \
         assert backtrace backtrace_symbols backtrace_symbols_fd backtrace_from_fp dlerror dlclose \
         dyld_stub_binder _dyld_image_count _dyld_get_image_header _dyld_get_image_vmaddr_slide \
         _dyld_get_image_slide _dyld_register_func_for_add_image _dyld_register_func_for_remove_image \
         _dyld_find_unwind_sections dyld_get_program_sdk_version dyld_get_active_platform getsectiondata getsectdata \
         getsectbyname getsegmentdata getsegbyname _mh_execute_header __dso_handle __register_frame \
         __deregister_frame __register_frame_info __deregister_frame_info __gcc_personality_v0 __cxa_atexit \
         __cxa_finalize __cxa_thread_atexit sys_icache_invalidate sys_dcache_flush sys_cache_control __clear_cache \
         ptrauth_strip __ubsan_default_options",
    ),
    (
        "its own processes, and what whoever starts it decides about them",
        "wait wait$NOCANCEL wait3 wait4 waitpid waitpid$NOCANCEL waitid waitid$NOCANCEL pclose getpid getppid getpgrp \
         setpgid setpgrp setsid setuid setgid seteuid setegid setreuid setregid setgroups initgroups \
         issetugid umask getrlimit setrlimit getpriority setpriority nice getprogname setprogname \
         _NSGetProgname _NSGetMachExecuteHeader pthread_atfork posix_spawnattr_init \
         posix_spawnattr_destroy posix_spawnattr_setflags posix_spawnattr_getflags posix_spawnattr_setpgroup \
         posix_spawnattr_getpgroup posix_spawnattr_setsigdefault posix_spawnattr_getsigdefault \
         posix_spawnattr_setsigmask posix_spawnattr_getsigmask posix_spawnattr_set_qos_class_np \
         posix_spawnattr_setspecialport_np posix_spawnattr_setexceptionports_np posix_spawnattr_setmacpolicyinfo_np \
         responsibility_spawnattrs_setdisclaim",
    ),
    (
        "how long something takes, and how busy the machine is: they are not the same twice, not even here",
        "sleep sleep$NOCANCEL usleep usleep$NOCANCEL nanosleep nanosleep$NOCANCEL pause pause$NOCANCEL alarm ualarm \
         setitimer getitimer clock times getrusage clock_getres mach_absolute_time mach_continuous_time \
         mach_approximate_time mach_continuous_approximate_time mach_timebase_info mach_wait_until getloadavg \
         host_statistics host_statistics64",
    ),
    (
        "they work with a date that somebody has asked for before",
        "gmtime gmtime_r timegm difftime asctime asctime_r \
         _ZNSt3__16chrono12system_clock9to_time_tERKNS0_10time_pointIS1_NS0_8durationIxNS_5ratioILl1ELl1000000EEEEEEE \
         _ZNSt3__16chrono12system_clock11from_time_tEl",
    ),
    (
        "chance, which is not the same twice either",
        "rand rand_r srand sranddev random srandom srandomdev initstate setstate drand48 erand48 lrand48 nrand48 \
         mrand48 jrand48 srand48 seed48 lcong48 arc4random arc4random_buf arc4random_uniform arc4random_stir \
         arc4random_addrandom getentropy SecRandomCopyBytes kSecRandomDefault uuid_generate uuid_generate_random \
         mktemp tmpnam",
    ),
    (
        "they tell the log of the system, and nobody hears back",
        "syslog syslog$DARWIN_EXTSN vsyslog openlog closelog setlogmask asl_log asl_new asl_free asl_open asl_close",
    ),
    (
        "rules about who can open a file, once we have seen who asks for them",
        "acl_free acl_init acl_dup acl_get_entry acl_create_entry acl_delete_entry acl_get_tag_type acl_set_tag_type \
         acl_get_permset acl_set_permset acl_add_perm acl_clear_perms acl_delete_perm acl_get_perm_np acl_valid \
         acl_to_text acl_from_text acl_size",
    ),
    (
        "blocks and memory of Objective-C, without its messages",
        "_Block_copy _Block_release _Block_object_assign _Block_object_dispose _NSConcreteStackBlock \
         _NSConcreteGlobalBlock _NSConcreteMallocBlock _objc_empty_cache _objc_empty_vtable",
    ),
    ("the version of a library of the system, which goes with that of the system", "curl_version curl_version_info"),
    (
        "zlib, when it does not open files",
        "adler32 adler32_combine adler32_z crc32 crc32_combine crc32_z compress compress2 compressBound uncompress \
         uncompress2 deflate deflateBound deflateCopy deflateEnd deflateInit2_ deflateInit_ deflateParams \
         deflatePrime deflateReset deflateSetDictionary deflateSetHeader deflateTune inflate inflateCopy inflateEnd \
         inflateGetHeader inflateInit2_ inflateInit_ inflatePrime inflateReset inflateReset2 inflateSetDictionary \
         inflateSync zError zlibVersion zlibCompileFlags get_crc_table",
    ),
];

/// Families with the same reasons, by how their names start.
const FAMILIES: &[&str] = &[
    // Memory.
    "malloc_",
    // Threads.
    "pthread_",
    "dispatch_",
    "_dispatch_",
    // How C++ and Rust go back when something fails.
    "_Unwind_",
    "__cxa_",
    // Memory and messages of C++, and its standard library.
    "_Zn",
    "_Zd",
    "_ZT",
    "_ZSt",
    "_ZNSt",
    "_ZNKSt",
    "_ZTI",
    // What the program writes in the log of the system.
    "os_log_",
    "_os_log_",
    "os_signpost_",
    "_os_signpost_",
    "os_activity_",
    "_os_activity_",
    // Hashes and encryption.
    "CC_",
    "CCHmac",
    "CCCrypt",
    "CCRandom",
    "CCKeyDerivation",
    // Memory of Objective-C, and text and lists of Core Foundation.
    "objc_",
    "OBJC_",
    "CFRelease",
    "CFRetain",
    "CFEqual",
    "CFHash",
    "CFGetTypeID",
    "CFArray",
    "CFBoolean",
    "CFData",
    "CFDictionary",
    "CFError",
    "CFNumber",
    "CFSet",
    "CFString",
    // Time zones, once somebody has one.
    "CFTimeZoneGet",
    "CFTimeZoneReset",
];

/// Those of a family that can look outside, by what is anywhere in their names.
const BLACK_SHEEP: &[&str] = &[
    // They change the folder of one thread.
    "pthread_chdir",
    "pthread_fchdir",
    // They open files.
    "dispatch_io",
    "filebuf",
    "fstream",
    "filesystem",
    // The date.
    "system_clock",
    "time_zone",
    "tzdb",
    // The variables with the language, if whoever makes one of these gives it an empty name. The name can be a text of
    // C or of C++, and come after another one that it takes the rest from.
    "6localeC1EPKc",
    "6localeC2EPKc",
    "6localeC1ERKNS_",
    "6localeC2ERKNS_",
    "6localeC1ERKS0_PKc",
    "6localeC2ERKS0_PKc",
    "6localeC1ERKS0_RKNS_",
    "6localeC2ERKS0_RKNS_",
    "11__mbstate_tEC1EPKc",
    "11__mbstate_tEC2EPKc",
    "_byname",
    "__time_get",
    "__time_put",
    // It looks for the file with the messages in that language.
    "8messagesI",
    // It can send any message.
    "objc_msgSend",
    "objc_getClass",
    "objc_lookUpClass",
];

/// The names of these look like those, but they only work with the text of a path.
const WHITE_SHEEP: &str = "10filesystem4path";

/// What we know about a function of the system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Known {
    /// We watch it. The number is its place in the list of those.
    Watched(u16),
    Harmless,
    Nothing,
}

const ROOM: usize = 4096;
const FREE: u16 = u16::MAX;
const IS_HARMLESS: u16 = u16::MAX - 1;

/// Finds what we know about a name in a few nanoseconds.
pub struct Names {
    /// Numbers that stand for the names.
    hashes: [u64; ROOM],
    /// What we know about each one, in the same place.
    known: [u16; ROOM],
}

impl Names {
    /// Those that are harmless.
    pub const fn of_harmless() -> Self {
        let mut names = Self { hashes: [0; ROOM], known: [FREE; ROOM] };
        let mut at = 0;
        while at < HARMLESS.len() {
            let mut rest = HARMLESS[at].1;
            while let Some((name, others)) = first_word(rest) {
                names.add(name, IS_HARMLESS);
                rest = others;
            }
            at += 1;
        }
        names
    }

    /// Adds one. The compiler does this, and it complains if it is there already.
    pub const fn add(&mut self, name: &str, known: u16) {
        let hash = hash(0, name.as_bytes());
        let mut place = hash as usize % ROOM;
        while self.known[place] != FREE {
            assert!(self.hashes[place] != hash, "a name is there twice");
            place = (place + 1) % ROOM;
        }
        self.hashes[place] = hash;
        self.known[place] = known;
    }

    /// `name` is as in C, without the line that the linker puts before.
    pub fn find(&self, name: &[u8]) -> Known {
        let hash = hash(0, name);
        let mut place = hash as usize % ROOM;
        loop {
            match self.known[place] {
                FREE if is_family(name) => return Known::Harmless,
                FREE => return Known::Nothing,
                _ if self.hashes[place] != hash => place = (place + 1) % ROOM,
                IS_HARMLESS => return Known::Harmless,
                watched => return Known::Watched(watched),
            }
        }
    }
}

const fn first_word(text: &str) -> Option<(&str, &str)> {
    let mut at = 0;
    while at < text.len() {
        if text.as_bytes()[at] == b' ' {
            return Some((text.split_at(at).0, text.split_at(at + 1).1));
        }
        at += 1;
    }
    if text.is_empty() { None } else { Some((text, "")) }
}

fn is_family(name: &[u8]) -> bool {
    let has = |part: &&str| name.windows(part.len()).any(|it| it == part.as_bytes());
    let is_one = FAMILIES.iter().any(|it| name.starts_with(it.as_bytes()));
    is_one && (has(&WHITE_SHEEP) || !BLACK_SHEEP.iter().any(has))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_we_know_about_some_names() {
        let mut names = Names::of_harmless();
        names.add("open", 7);
        for (name, expected) in [
            ("open", Known::Watched(7)),
            ("memcpy", Known::Harmless),
            // The first of a list, and the last one of all.
            ("exit", Known::Harmless),
            ("get_crc_table", Known::Harmless),
            ("mem", Known::Nothing),
            ("memcpy ", Known::Nothing),
            ("", Known::Nothing),
            ("shm_open", Known::Nothing),
            // It says what is in a variable, and `mktemp` does not.
            ("tempnam", Known::Nothing),
            ("pthread_create", Known::Harmless),
            ("pthread_chdir_np", Known::Nothing),
            ("a_pthread_create", Known::Nothing),
            ("dispatch_io_create_with_path", Known::Nothing),
            ("objc_release", Known::Harmless),
            ("objc_msgSend", Known::Nothing),
            ("_ZNSt3__14coutE", Known::Harmless),
            // The language of C++ that is in use, and a copy of it. The rest look for one by its name.
            ("_ZNSt3__16localeC1Ev", Known::Harmless),
            ("_ZNSt3__16localeC1ERKS0_", Known::Harmless),
            ("_ZNSt3__16localeC1ERKS0_S2_i", Known::Harmless),
            ("_ZNSt3__16localeC1EPKc", Known::Nothing),
            ("_ZNSt3__16localeC1ERKNS_12basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEE", Known::Nothing),
            ("_ZNSt3__16localeC2ERKS0_PKci", Known::Nothing),
            ("_ZNSt3__16localeC1ERKS0_RKNS_12basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEEi", Known::Nothing),
            ("_ZNSt3__115numpunct_bynameIcEC1EPKcm", Known::Nothing),
            ("_ZNSt3__18messagesIcE2idE", Known::Nothing),
            ("_ZNSt3__17codecvtIwc11__mbstate_tEC1EPKcm", Known::Nothing),
            ("_ZNSt3__118__time_get_storageIcEC1EPKc", Known::Nothing),
            ("_ZNSt3__110__time_putC1EPKc", Known::Nothing),
            ("_ZNSt3__113basic_filebufIcNS_11char_traitsIcEEE4openEPKcj", Known::Nothing),
            ("_ZNKSt3__14__fs10filesystem4path13__parent_pathEv", Known::Harmless),
            ("_ZNSt3__14__fs10filesystem8__statusERKNS1_4pathEPNS_10error_codeE", Known::Nothing),
        ] {
            assert_eq!(names.find(name.as_bytes()), expected, "{name}");
        }
    }

    #[test]
    #[should_panic(expected = "a name is there twice")]
    fn a_name_has_only_one_place() {
        Names::of_harmless().add("memcpy", 0);
    }
}

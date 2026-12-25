//! What a script could do without our seeing it.
//!
//! Our library sees the calls to the functions that it takes the place of, and no others. So here are the others that
//! say nothing of the machine and leave nothing on it, or nothing that matters. If a program has any that is in neither
//! place, what it does is not for others.

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io;
use std::path::Path;

use super::log::Acts;
use crate::arguments::Reason;
use crate::mach::Program;

/// Functions that work on what is already open or in memory, start and end threads, or wait. They come from what the
/// scripts of some sixty packages use, and from what the standard library can use.
const HARMLESS: &str = "
    __NSConcreteGlobalBlock __NSConcreteStackBlock __Unwind_Backtrace __Unwind_DeleteException __Unwind_GetDataRelBase
    __Unwind_GetIP __Unwind_GetIPInfo __Unwind_GetLanguageSpecificData __Unwind_GetRegionStart __Unwind_GetTextRelBase
    __Unwind_RaiseException __Unwind_Resume __Unwind_SetGR __Unwind_SetIP __dyld_get_image_header __dyld_get_image_name
    __dyld_get_image_vmaddr_slide __dyld_image_count __exit __tlv_atexit __tlv_bootstrap dyld_stub_binder

    ___DefaultRuneLocale __DefaultRuneLocale ___bzero ___chkstk_darwin ___error ___maskrune ___memcpy_chk ___memmove_chk
    ___memset_chk ___snprintf_chk ___srget ___stack_chk_fail ___stack_chk_guard ___stderrp ___stdinp ___stdoutp
    ___strcat_chk ___strcpy_chk ___strncpy_chk ___tolower ___toupper ___vsnprintf_chk

    _abort _abs _aligned_alloc _atexit _atoi _bcmp _bsearch _bzero _calloc _ceil _exit _exp _fclose _feof _ferror
    _fflush _fgetc _fgets _fileno _floor _fmod _fprintf _fputc _fputs _fread _free _freelocale _fseek _ftell _fwrite
    _getc _isatty _log _malloc _malloc_size _memchr _memcmp _memcpy _memmem _memmove _memset _memset_pattern16
    _nl_langinfo_l _perror _posix_memalign _pow _printf _putc _putchar _puts _qsort _realloc _round _snprintf _sprintf
    _sqrt _sscanf _strcasecmp _strcat _strchr _strcmp _strcpy _strcspn _strdup _strerror _strerror_r _strlcat _strlcpy
    _strlen _strncasecmp _strncat _strncmp _strncpy _strndup _strnlen _strpbrk _strrchr _strsep _strspn _strstr _strtod
    _strtok _strtok_r _strtol _strtoll _strtoul _strtoull _trunc _ungetc _vfprintf _vsnprintf

    _CCRandomGenerateBytes _arc4random_buf _confstr _getentropy _getpagesize _sysconf

    _dispatch_release _dispatch_semaphore_create _dispatch_semaphore_signal _dispatch_semaphore_wait _dispatch_time
    _kevent _kill _kqueue _mach_absolute_time _mach_timebase_info _nanosleep _pause _poll _pthread_attr_destroy
    _pthread_attr_init _pthread_attr_setstacksize _pthread_cond_broadcast _pthread_cond_destroy _pthread_cond_init
    _pthread_cond_signal _pthread_cond_timedwait _pthread_cond_timedwait_relative_np _pthread_cond_wait _pthread_create
    _pthread_detach _pthread_get_stackaddr_np _pthread_get_stacksize_np _pthread_getspecific _pthread_join
    _pthread_key_create _pthread_key_delete _pthread_kill _pthread_mutex_destroy _pthread_mutex_init _pthread_mutex_lock
    _pthread_mutex_trylock _pthread_mutex_unlock _pthread_mutexattr_destroy _pthread_mutexattr_init
    _pthread_mutexattr_settype _pthread_once _pthread_self _pthread_setname_np _pthread_setspecific _pthread_sigmask
    _pthread_threadid_np _sched_yield _sigaction _sigaddset _sigaltstack _sigemptyset _signal _usleep

    _chroot _closedir _copyfile_state_alloc _copyfile_state_free _copyfile_state_get _dirfd _dlclose _dlerror _dup
    _fdatasync _fdopendir _flock _fstat _fsync _ftruncate _ioctl _lseek _madvise _mmap _mprotect _munmap _pipe _pread
    _preadv _pwrite _pwritev _read _readdir _readdir_r _readv _rewinddir _write _writev

    _posix_spawn_file_actions_addclose _posix_spawn_file_actions_adddup2 _posix_spawn_file_actions_destroy
    _posix_spawn_file_actions_init _posix_spawnattr_destroy _posix_spawnattr_init _posix_spawnattr_setflags
    _posix_spawnattr_setpgroup _posix_spawnattr_setsigdefault _posix_spawnattr_setsigmask _setgid _setgroups _setpgid
    _setsid _setuid _waitpid

    _setenv _unsetenv
";

/// Makes sure that we could see all that matters in a script and in the programs that let us in. `library` is what we
/// had in them.
pub(super) fn check(script: &Path, acts: &Acts, library: &Path) -> Result<(), Reason> {
    // It has to call every function whose place it takes. So whatever it calls for itself has to be harmless.
    let (seen, _) = read(library)?;
    let known: HashSet<&str> = HARMLESS.split_whitespace().chain(seen.iter().map(String::as_str)).collect();
    let others = acts.loaded.iter().map(Path::new).filter(|it| *it != script);
    for program in [script].into_iter().chain(others) {
        let (imports, calls_the_kernel) = read(program)?;
        if let Some(name) = imports.iter().find(|it| !known.contains(it.as_str())) {
            let name = name.strip_prefix('_').unwrap_or(name);
            return Err(format!("it can use {name}, and we would not see it"));
        }
        if calls_the_kernel {
            return Err("it can call the kernel by itself, and we would not see it".into());
        }
    }
    Ok(())
}

/// The functions that a program takes from the system, and whether it can do without them.
fn read(program: &Path) -> Result<(BTreeSet<String>, bool), Reason> {
    let read = || {
        let file = File::open(program)?;
        let program = Program::read(&file)?.ok_or(io::ErrorKind::InvalidData)?;
        Ok((program.imports()?, program.calls_the_kernel()?))
    };
    read().map_err(|error: io::Error| format!("{} cannot be read: {error}", program.display()))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    #[test]
    fn a_program_that_can_do_more_than_we_see_is_found_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        // Each one is a library that calls the same functions as a program would.
        for (name, calls) in [
            ("ours", "open(\"a\", 0); getpid();"),
            ("quiet", "open(\"a\", 0); write(1, \"a\", 1);"),
            ("loud", "open(\"a\", 0); getuid();"),
            ("alone", "open(\"a\", 0); __asm__ volatile(\"svc #0x80\");"),
        ] {
            let source = path(&format!("{name}.c"));
            fs::write(&source, format!("#include <fcntl.h>\n#include <unistd.h>\nvoid f(void) {{ {calls} }}\n"))
                .unwrap();
            let mut cc = Command::new("cc");
            // Nobody runs them, so a Mac with Intel can make them too.
            cc.args(["-arch", "arm64", "-dynamiclib"]).arg(source).arg("-o").arg(path(name));
            assert!(cc.status().unwrap().success());
        }
        let loaded = |names: &[&str]| {
            let loaded = names.iter().map(|it| path(it).display().to_string()).collect();
            Acts { loaded, ..Acts::default() }
        };
        let check = |script: &str, others: &[&str]| check(&path(script), &loaded(others), &path("ours"));
        assert_eq!(check("quiet", &["quiet"]), Ok(()));
        for (script, others) in [("loud", &["loud"][..]), ("quiet", &["quiet", "loud"])] {
            assert_eq!(check(script, others), Err("it can use getuid, and we would not see it".into()));
        }
        // It does the same as another one, with nobody in between.
        assert_eq!(check("alone", &[]), Err("it can call the kernel by itself, and we would not see it".into()));
        assert!(check("quiet", &["alone"]).is_err());
        fs::write(path("text"), "#!/bin/sh\n").unwrap();
        assert!(check("text", &[]).unwrap_err().contains("cannot be read"));
        assert!(check("nothing", &[]).unwrap_err().contains("cannot be read"));
    }
}

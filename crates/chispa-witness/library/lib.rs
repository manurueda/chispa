//! Goes into a test program, and into the programs that it starts, to write down what they look at. Or into a compiler,
//! for its macros (`compiler`), also through whoever starts it (`stand_in`).
//!
//! The system loads this library before the program starts. In the program and in each library that does not come
//! with the system, we change the addresses of the functions of the system that they call. So we are in between, and
//! only there: what the system does by itself goes on as if we were not here. After each call that we watch, we write
//! a line in a log that all these programs have in memory. The other side, in `src`, makes sense of the lines.
//!
//! Many functions of the system have nothing to do with us, and their names are in a list with the reasons. If a
//! program calls one that is in no list, we write its name, and nobody will believe that they know all that the
//! program looked at.
//!
//! There is no standard library here, nothing waits for anybody and nothing asks for memory: this runs inside
//! somebody else's program, in any of its threads, and also after a `fork`, when almost nothing is allowed.
//!
//! What this does not see:
//!
//! - what a program asks the kernel for by itself, if it makes the code for that while it runs;
//! - what it reads from the files that it already had open when it started, such as its standard input, and what it
//!   asks its terminal;
//! - the list of variables, if the function that starts one of its libraries looks at its third argument, or if
//!   somebody looks for it after the arguments of the program, as only Go does that we know;
//! - where the system looks for a library because a variable of the system says so;
//! - what the libraries of the system look at when they are loaded, such as an `Info.plist` next to the program;
//! - what is only true for a moment, or never twice: how long things take, how much memory is free, chance.

#![no_std]

mod compiler;
mod elsewhere;
mod entry;
mod files;
mod kernel;
mod libraries;
mod machine;
mod network;
mod programs;
mod shared;
mod stand_in;
mod start;
mod std_names;
mod variables;

use core::ffi::c_void;

use compiler::by_a_compiler;
use entry::{LOG, LOG_OF_MACROS};
use shared::call::How::{After, Around, Instead, Through};
use shared::call::{Call, How, Watched, names};
use shared::names::Names;

/// The system calls this before anything of the program starts.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static START: extern "C" fn() = start;

extern "C" fn start() {
    // SAFETY: these are functions like the system wants.
    let hear_of_each_library = |loaded| unsafe { shared::system::_dyld_register_func_for_add_image(loaded) };
    if programs::arrive(LOG) {
        hear_of_each_library(libraries::loaded);
    } else if !compiler::is_here() {
        if programs::pass_on(LOG_OF_MACROS) {
            hear_of_each_library(stand_in::loaded);
        }
    } else if programs::arrive(LOG_OF_MACROS) {
        hear_of_each_library(compiler::loaded);
        compiler::has_started();
    }
}

/// What we know about each name.
static NAMES: Names = names(WATCHED);

const fn watch(name: &'static str, how: How) -> Watched {
    Watched { name, how }
}

/// For those where we only look at what is going to happen.
fn nothing_after(_: &mut Call) {}

/// The functions that we watch.
static WATCHED: &[Watched] = &[
    // Files.
    watch("open", Around(files::before_open, files::after_open)),
    watch("open$NOCANCEL", Around(files::before_open, files::after_open)),
    watch("openat", Around(files::before_openat, files::after_openat)),
    watch("openat$NOCANCEL", Around(files::before_openat, files::after_openat)),
    watch("creat", Around(files::before_creat, files::after_creat)),
    watch("fopen", Around(files::before_fopen, files::after_fopen)),
    watch("fopen$DARWIN_EXTSN", Around(files::before_fopen, files::after_fopen)),
    watch("freopen", Around(files::before_fopen, files::after_fopen)),
    watch("freopen$DARWIN_EXTSN", Around(files::before_fopen, files::after_fopen)),
    watch("stat", After(files::after_stat)),
    watch("stat64", After(files::after_stat)),
    watch("lstat", After(files::after_lstat)),
    watch("lstat64", After(files::after_lstat)),
    watch("fstat", After(files::after_fstat)),
    watch("fstat64", After(files::after_fstat)),
    watch("fstatat", After(files::after_fstatat)),
    watch("fstatat64", After(files::after_fstatat)),
    watch("access", After(files::after_access)),
    watch("faccessat", After(files::after_faccessat)),
    watch("readlink", After(files::after_readlink)),
    watch("readlinkat", After(files::after_readlinkat)),
    watch("realpath", After(files::after_realpath)),
    watch("realpath$DARWIN_EXTSN", After(files::after_realpath)),
    watch("statfs", After(files::after_statfs)),
    watch("statfs64", After(files::after_statfs)),
    watch("statvfs", After(files::after_statfs)),
    watch("pathconf", After(files::after_statfs)),
    watch("getattrlist", After(files::after_getattrlist)),
    watch("getattrlistat", After(files::after_getattrlistat)),
    watch("fgetattrlist", After(files::after_fgetattrlist)),
    watch("getattrlistbulk", After(files::after_getattrlistbulk)),
    watch("getxattr", After(files::after_getxattr)),
    watch("listxattr", After(files::after_getxattr)),
    watch("fgetxattr", After(files::after_fgetxattr)),
    watch("flistxattr", After(files::after_fgetxattr)),
    watch("fcntl", After(files::after_fcntl)),
    watch("fcntl$NOCANCEL", After(files::after_fcntl)),
    // Folders.
    watch("opendir", After(files::after_opendir)),
    watch("fdopendir", After(files::after_fdopendir)),
    watch("scandir", After(files::after_scandir)),
    watch("chdir", After(files::after_chdir)),
    watch("fchdir", After(files::after_fchdir)),
    watch("getcwd", After(files::after_asking_where_it_is)),
    watch("getwd", After(files::after_asking_where_it_is)),
    watch("_NSGetExecutablePath", After(files::after_asking_where_it_is)),
    watch("_dyld_get_image_name", After(files::after_asking_where_it_is)),
    watch("dladdr", After(files::after_asking_where_it_is)),
    // What changes files.
    watch("mkdir", After(files::after_mkdir)),
    watch("mkdirat", After(files::after_mkdirat)),
    watch("mkfifo", After(files::after_mkdir)),
    watch("mkfifoat", After(files::after_mkdirat)),
    watch("mkstemp", After(files::after_mkstemp)),
    watch("mkstemps", After(files::after_mkstemp)),
    watch("mkostemp", After(files::after_mkstemp)),
    watch("mkostemps", After(files::after_mkstemp)),
    watch("mkdtemp", After(files::after_mkdtemp)),
    watch("unlink", After(files::after_unlink)),
    watch("unlinkat", After(files::after_unlinkat)),
    watch("remove", After(files::after_unlink)),
    watch("rmdir", After(files::after_rmdir)),
    watch("rename", Around(files::before_rename, files::after_rename)),
    watch("renamex_np", Around(files::before_rename, files::after_renamex)),
    watch("renameat", Around(files::before_renameat, files::after_renameat)),
    watch("renameatx_np", Around(files::before_renameat, files::after_renameatx)),
    watch("link", After(files::after_link)),
    watch("linkat", After(files::after_linkat)),
    watch("symlink", After(files::after_symlink)),
    watch("symlinkat", After(files::after_symlinkat)),
    watch("clonefile", After(files::after_clonefile)),
    watch("clonefileat", After(files::after_clonefileat)),
    watch("fclonefileat", After(files::after_fclonefileat)),
    watch("copyfile", After(files::after_copyfile)),
    watch("truncate", After(files::after_changing)),
    watch("chmod", After(files::after_changing)),
    watch("chown", After(files::after_changing)),
    watch("chflags", After(files::after_changing)),
    watch("utime", After(files::after_changing)),
    watch("utimes", After(files::after_changing)),
    watch("setxattr", After(files::after_changing)),
    watch("removexattr", After(files::after_changing)),
    watch("setattrlist", After(files::after_changing)),
    watch("lchmod", After(files::after_changing_itself)),
    watch("lchown", After(files::after_changing_itself)),
    watch("lchflags", After(files::after_changing_itself)),
    watch("lutimes", After(files::after_changing_itself)),
    watch("fchmodat", After(files::after_changing_inside)),
    watch("fchownat", After(files::after_changing_inside)),
    watch("utimensat", After(files::after_changing_inside)),
    watch("setattrlistat", After(files::after_changing_inside)),
    watch("fchmod", After(files::after_changing_what_is_open)),
    watch("fchown", After(files::after_changing_what_is_open)),
    watch("fchflags", After(files::after_changing_what_is_open)),
    watch("futimes", After(files::after_changing_what_is_open)),
    watch("futimens", After(files::after_changing_what_is_open)),
    watch("fsetxattr", After(files::after_changing_what_is_open)),
    watch("fremovexattr", After(files::after_changing_what_is_open)),
    watch("fsetattrlist", After(files::after_changing_what_is_open)),
    // Cargo uses these to say that a folder should not be in the copies that people keep of their disks.
    watch("CFURLCreateFromFileSystemRepresentation", After(files::after_making_a_url)),
    watch("CFURLSetResourcePropertyForKey", After(files::after_changing_a_url)),
    // Libraries.
    watch("dlopen", Around(libraries::before_dlopen, libraries::after_dlopen)),
    watch("dlsym", Through(shared::call::dlsym as *const c_void, libraries::after_dlsym)),
    // Variables.
    watch("getenv", After(variables::after_getenv)),
    watch("setenv", After(variables::after_setenv)),
    watch("unsetenv", After(variables::after_unsetenv)),
    watch("putenv", After(variables::after_putenv)),
    watch("_NSGetEnviron", After(variables::after_environ)),
    watch("getopt_long", After(machine::after_getopt)),
    watch("getopt_long_only", After(machine::after_getopt)),
    // Programs.
    watch("posix_spawn", Instead(programs::posix_spawn as *const c_void)),
    watch("posix_spawnp", Instead(programs::posix_spawnp as *const c_void)),
    watch("execve", Instead(programs::execve as *const c_void)),
    watch("execv", Instead(programs::execv as *const c_void)),
    watch("execvp", Instead(programs::execvp as *const c_void)),
    watch("fork", Around(programs::before_fork, programs::after_fork)),
    watch("vfork", Around(programs::before_vfork, programs::after_fork)),
    watch("system", Around(programs::before_shell, nothing_after)),
    watch("popen", Around(programs::before_shell, nothing_after)),
    watch("popen$DARWIN_EXTSN", Around(programs::before_shell, nothing_after)),
    watch("posix_spawnattr_setbinpref_np", After(programs::after_choosing_a_processor)),
    watch("posix_spawnattr_setarchpref_np", After(programs::after_choosing_a_kind_of_processor)),
    watch("posix_spawn_file_actions_init", After(elsewhere::after_making_a_list)),
    watch("posix_spawn_file_actions_destroy", Around(elsewhere::before_throwing_a_list_away, nothing_after)),
    watch("posix_spawn_file_actions_addchdir", Around(elsewhere::before_adding, elsewhere::after_addchdir)),
    watch("posix_spawn_file_actions_addchdir_np", Around(elsewhere::before_adding, elsewhere::after_addchdir)),
    watch("posix_spawn_file_actions_addfchdir", Around(elsewhere::before_adding, elsewhere::after_addfchdir)),
    watch("posix_spawn_file_actions_addfchdir_np", Around(elsewhere::before_adding, elsewhere::after_addfchdir)),
    watch("posix_spawn_file_actions_addopen", Around(elsewhere::before_adding, programs::after_addopen)),
    watch("posix_spawn_file_actions_addclose", Around(elsewhere::before_adding, elsewhere::after_adding)),
    watch("posix_spawn_file_actions_adddup2", Around(elsewhere::before_adding, elsewhere::after_adding)),
    watch("posix_spawn_file_actions_addinherit_np", Around(elsewhere::before_adding, elsewhere::after_adding)),
    watch("kill", After(programs::after_sending_a_signal)),
    watch("killpg", After(programs::after_sending_a_signal)),
    watch("getpgid", After(programs::after_reaching_a_process)),
    watch("getsid", After(programs::after_reaching_a_process)),
    watch("proc_pid_rusage", After(programs::after_reaching_a_process)),
    watch("proc_pidinfo", After(machine::after_proc_pidinfo)),
    watch("proc_pidpath", After(machine::after_proc_pidpath)),
    watch("proc_name", After(machine::after_proc_pidpath)),
    // The network.
    watch("socket", After(network::after_socket)),
    watch("bind", After(network::after_bind)),
    watch("connect", After(network::after_connect)),
    watch("connect$NOCANCEL", After(network::after_connect)),
    watch("sendto", After(network::after_sendto)),
    watch("sendto$NOCANCEL", After(network::after_sendto)),
    watch("sendmsg", After(network::after_sendmsg)),
    watch("sendmsg$NOCANCEL", After(network::after_sendmsg)),
    watch("getaddrinfo", After(network::after_getaddrinfo)),
    watch("getnameinfo", After(network::after_getnameinfo)),
    watch("ioctl", After(network::after_ioctl)),
    watch("curl_global_init", After(network::after_curl_global_init)),
    // The date.
    watch("clock_gettime", Instead(machine::clock_gettime as *const c_void)),
    watch("clock_gettime_nsec_np", After(machine::after_clock_gettime_nsec)),
    watch("gettimeofday", After(machine::after_date)),
    watch("time", After(machine::after_date)),
    watch("ftime", After(machine::after_date)),
    watch("timespec_get", After(machine::after_date)),
    watch("xpc_date_create_from_current", After(machine::after_date)),
    watch("_ZNSt3__16chrono12system_clock3nowEv", After(machine::after_date)),
    watch("localtime", After(machine::after_time_zone)),
    watch("localtime_r", After(machine::after_time_zone)),
    watch("mktime", After(machine::after_time_zone)),
    watch("timelocal", After(machine::after_time_zone)),
    watch("ctime", After(machine::after_time_zone)),
    watch("ctime_r", After(machine::after_time_zone)),
    watch("strftime", After(machine::after_time_zone)),
    watch("strftime_l", After(machine::after_time_zone)),
    watch("wcsftime", After(machine::after_time_zone)),
    watch("wcsftime_l", After(machine::after_time_zone)),
    watch("strptime", After(machine::after_time_zone)),
    watch("strptime_l", After(machine::after_time_zone)),
    watch("tzset", After(machine::after_time_zone)),
    watch("CFTimeZoneCopySystem", After(machine::after_name_of_time_zone)),
    watch("CFTimeZoneCopyDefault", After(machine::after_name_of_time_zone)),
    // The language.
    watch("setlocale", After(machine::after_setlocale)),
    watch("newlocale", After(machine::after_newlocale)),
    // The machine and its users.
    watch("sysconf", After(machine::after_sysconf)),
    watch("sysctl", After(machine::after_sysctl)),
    watch("sysctlbyname", After(machine::after_sysctlbyname)),
    watch("_ZNSt3__16thread20hardware_concurrencyEv", After(machine::after_asking_for_processors)),
    watch("uname", After(machine::after_uname)),
    watch("gethostname", After(machine::after_asking_for_its_name)),
    watch("confstr", After(machine::after_confstr)),
    watch("getuid", After(machine::after_asking_for_users)),
    watch("geteuid", After(machine::after_asking_for_users)),
    watch("getgid", After(machine::after_asking_for_users)),
    watch("getegid", After(machine::after_asking_for_users)),
    watch("getgroups", After(machine::after_asking_for_users)),
    watch("getgroups$DARWIN_EXTSN", After(machine::after_asking_for_users)),
    watch("getgrouplist", After(machine::after_asking_for_users)),
    watch("getlogin", After(machine::after_asking_for_users)),
    watch("getlogin_r", After(machine::after_asking_for_users)),
    watch("getpwnam", After(machine::after_asking_for_users)),
    watch("getpwnam_r", After(machine::after_asking_for_users)),
    watch("getpwuid", After(machine::after_asking_for_users)),
    watch("getpwuid_r", After(machine::after_asking_for_users)),
    watch("getgrnam", After(machine::after_asking_for_users)),
    watch("getgrnam_r", After(machine::after_asking_for_users)),
    watch("getgrgid", After(machine::after_asking_for_users)),
    watch("getgrgid_r", After(machine::after_asking_for_users)),
    // What macros can ask of the compiler.
    watch("_NSGetArgc", After(compiler::after_asking_for_words)),
    watch("_NSGetArgv", After(compiler::after_asking_for_words)),
    // What the compiler does itself.
    watch(by_a_compiler!(open), After(compiler::after_open)),
    watch(by_a_compiler!(posix_spawn), Around(compiler::before_spawn, nothing_after)),
    watch(by_a_compiler!(posix_spawnp), Around(compiler::before_spawn, nothing_after)),
    watch(by_a_compiler!(execv), Around(compiler::before_exec, nothing_after)),
    watch(by_a_compiler!(execve), Around(compiler::before_exec, nothing_after)),
    watch(by_a_compiler!(execvp), Around(compiler::before_exec, nothing_after)),
    watch(by_a_compiler!(linkat), Instead(compiler::linkat as *const c_void)),
];

/// Nothing here can panic, but the language wants an answer. A program that stops is better than one that hangs.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it never comes back.
    unsafe { shared::system::abort() }
}

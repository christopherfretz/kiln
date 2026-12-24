// Diagnostic ids `drv_*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

drv_argument_not_allowed_with = Error (2) "invalid argument '{0}' not allowed with '{1}'";
// WP-941: `-fcoverage-mapping` without `-fprofile-instr-generate`.
drv_argument_only_allowed_with = Error (2) "invalid argument '{0}' only allowed with '{1}'";
drv_argument_unused = Warning [UnusedCommandLineArgument] (1) "argument unused during compilation: '{0}'";
drv_cannot_execute = Error (2) "unable to execute command: {0}: {1}";
drv_cannot_open_output = Error (2) "unable to open output file '{0}': '{1}'";
drv_cannot_read_input = Fatal (2) "cannot read '{0}': {1}";
drv_cannot_read_predefines = Fatal (2) "cannot read the predefined macros '{0}': {1}";
// WP-4488: Clang configuration files are refused before a job is prepared.
drv_clang_config_environment = Error (1) "cannot account for Clang driver configuration with '{0}' set";
drv_clang_config_option = Error (1) "Clang driver configuration option '{0}' is not supported by kiln";
drv_clang_config_search = Error (2) "cannot check Clang driver configuration at '{0}': {1}";
drv_clang_default_config = Error (1) "Clang default configuration file '{0}' may be read by the command and is not supported by kiln";
// WP-1000: clang's x86 `-m3dnow` / `-m3dnowa` (accepted, dropped).
drv_clang_unsupported = Warning (1) "the clang compiler does not support '{0}'";
drv_command_failed = Error (2) "{0} command failed with exit code {1} (use -v to see invocation)";
drv_command_signalled = Error (1) "{0} command failed due to signal (use -v to see invocation)";
// WP-920: `-MJ <file>` (clang's JSON compilation-database fragment).
drv_compilation_database = Error (2) "compilation database '{0}' could not be opened: {1}";
// WP-1863: the legacy `-fsanitize-coverage=` values.
drv_deprecated_arg = Warning [Deprecated] (2) "argument '{0}' is deprecated, use '{1}' instead";
drv_emit_llvm_link = Error (0) "-emit-llvm cannot be used when linking";
// WP-1995: an evaluation session refuses a translation unit with errors.
drv_eval_session_tu_errors = Error (1) "cannot open an evaluation session: the translation unit has {0} error(s)";
drv_framework_dir_ignored = Warning (1) "ignoring framework directory '{0}' (kiln does not search frameworks)";
// WP-2391 (tooling clients): `FrontEndOptions::overlay` creates files, which
// no module file the command line names can be checked against
// (spec/driver.md "Front-end library entry").
drv_front_end_overlay_creates = Error (2) "the overlay creates '{0}', which the module file '{1}' cannot be checked against";
// WP-2390 (tooling clients): `FrontEndOptions::overlay` replaces (WP-2391:
// or removes) an input of a module file the command line names
// (spec/driver.md "Front-end library entry").
drv_front_end_overlay_input = Error (2) "the overlay replaces or removes '{0}', an input of the module file '{1}'";
// WP-2120 (tooling clients): `kiln_driver::front_end` refuses `-verify` and
// `-include-pch` (and the PCH snapshot modes), which it does not run.
drv_front_end_unsupported = Error (1) "'{0}' is not supported by the front-end library entry";
// WP-1371: `-fkiln-backend=hod` (spec/driver.md "Back-end selection").
// WP-1477: the fallback succeeds, so a blanket `-Werror` does not
// promote it; `-Werror=hod-fallback` does.
drv_hod_failed = WarningNoWerror [HodFallback] (2) "hod failed ({0}): {1}; falling back to llc";
drv_hod_failed_strict = Error (2) "hod failed ({0}): {1} (KILN_HOD_STRICT=1: no fallback)";
drv_hod_not_found = Error (1) "-fkiln-backend=hod: no hod executable found (searched {0})";
// WP-1990: a host-call handler with an output that outlives the
// compilation (spec/host-calls.md §6).
drv_host_calls_artifact = Error (1) "-fkiln-host-call-test-handler cannot be used when writing {0}";
drv_ignoring_tabstop = Warning (2) "ignoring invalid -ftabstop value '{0}', using default value {1}";
// WP-1798: clang `err_drv_incompatible_fp_eval_method_options`.
drv_incompatible_fp_eval_method_options = Error (1) "option 'ffp-eval-method' cannot be used with option {0:'fapprox-func'|'mreassociate'|'freciprocal'}";
// WP-1331: clang `warn_drv_input_file_unused` (`'assembler'`: a `.s` under `-S`, `-E`, `-fsyntax-only`, `-M`).
drv_input_unused = Warning [UnusedCommandLineArgument] (2) "{0}: '{1}' input unused";
// WP-1487: clang `err_fe_invalid_alignment` (`-fnew-alignment=`, `-faligned-new=`).
drv_invalid_alignment = Error (2) "invalid value '{1}' in '{0}'; alignment must be a power of 2";
// WP-811: a driver option spelled like a warning (`-Wframe-larger-than=N`);
// WP-813: `-fpatchable-function-entry=` with a malformed value.
drv_invalid_argument_to_option = Error (2) "invalid argument '{0}' to -{1}";
drv_invalid_gcc_install_dir = Error (1) "'{0}' does not contain a GCC installation";
drv_invalid_int_value = Error (2) "invalid integral value '{1}' in '{0}'";
drv_invalid_stdlib_name = Error (1) "invalid library name in argument '{0}'";
// WP-1633: clang `err_drv_invalid_unwindlib_name`.
drv_invalid_unwindlib_name = Error (1) "invalid unwind library name in argument '{0}'";
drv_invalid_value = Error (2) "invalid value '{1}' in '{0}'";
drv_language_not_recognized = Error (1) "language not recognized: '{0}'";
// WP-1419: clang `warn_drv_large_data_threshold_invalid_code_model` (x86-64).
drv_large_data_threshold_invalid_code_model = Warning [UnusedCommandLineArgument] (1) "'{0}' only applies to medium and large code models";
drv_linker_input_unused = Warning [UnusedCommandLineArgument] (1) "{0}: 'linker' input unused";
// WP-1016: LLVM discovery (spec/driver.md "LLVM discovery").
drv_llvm_dir_invalid = Error (3) "'{0}' (from {1}) is not a usable LLVM installation: {2}";
drv_llvm_install_hint = Note (1) "install LLVM {0} with clang (docs/COMPATIBILITY.md \"Runtime dependencies\"), or name an installation with --llvm-dir=<dir> or KILN_LLVM_DIR";
drv_llvm_not_found = Error (1) "no supported LLVM installation found (kiln supports LLVM {0})";
drv_llvm_not_on_path = Note (1) "not found on PATH: {0}";
drv_llvm_tried = Note (2) "skipped '{0}': {1}";
drv_llvm_unsupported = Error (4) "unsupported LLVM major {0} at '{1}' (from {2}); kiln supports LLVM {3}";
// WP-1863: `-fsanitize-coverage-allowlist=` / `-ignorelist=`.
drv_malformed_sanitizer_coverage_allowlist = Error (1) "malformed sanitizer coverage allowlist: '{0}'";
drv_malformed_sanitizer_coverage_ignorelist = Error (1) "malformed sanitizer coverage ignorelist: '{0}'";
// WP-1032: a sanitizer ignorelist LLVM's `SpecialCaseList` rejects.
drv_malformed_sanitizer_ignorelist = Error (1) "malformed sanitizer ignorelist: '{0}'";
// WP-920: `-MG` lists missing headers only for `-M`/`-MM`.
drv_mg_requires_m_or_mm = Error (0) "option '-MG' requires '-M' or '-MM'";
drv_missing_argument = Error (2) "argument to '{0}' is missing (expected {1} value)";
drv_module_file_nameless = Warning [EagerLoadCxxNamedModules] (0) "the form '-fmodule-file=<BMI-path>' is deprecated for standard C++ named modules;consider to use '-fmodule-file=<module-name>=<BMI-path>' instead";
// WP-1744: clang `err_module_header_file_not_found` (`-fmodule-header=user|system`).
drv_module_header_not_found = Fatal (1) "module header file '{0}' not found";
drv_no_input_files = Error (0) "no input files";
drv_no_such_file = Error (1) "no such file or directory: '{0}'";
drv_not_implemented = Error (1) "{0} is not implemented yet";
// WP-1331: the standards an invalid `-std=` value lists, one per note.
drv_note_use_std = Note (2) "use {0} for '{1}' standard";
drv_opt_not_valid_on_target = Error (1) "option '{0}' cannot be specified on this target";
// ----- WP-228 (driver flags a target does not support)
drv_option_ignored = Warning [OptionIgnored] (2) "'{0}' does not support '{1}'; flag ignored";
drv_out_file_multiple = Error (0) "cannot specify -o when generating multiple output files";
// WP-1795: clang 22 `warn_drv_overriding_complex_range`: {0} the flag
// that implied the old range, {1} the overriding flag, {2}/{3} the old
// and new range names.
drv_overriding_complex_range = Warning [OverridingComplexRange] (4) "'{1}' sets complex range to \"{3}\" overriding the setting of \"{2}\" that was implied by '{0}'";
// WP-1795: clang `warn_drv_overriding_option` (the `-ffp-model=` cases).
drv_overriding_option = Warning [OverridingOption] (2) "overriding '{0}' option with '{1}'";
// WP-1023: precompiled headers (spec/driver.md "Precompiled headers");
// a `{N:}` in a `_19` row consumes the precompiled file's name, which
// clang 19's wording does not show.
drv_pch_clang = Fatal (1) "file '{0}' is a precompiled header built by clang; kiln reads only its own precompiled headers";
drv_pch_config_bool = Error (4) "{0} was {1:disabled|enabled} in precompiled file '{2}' but is currently {3:disabled|enabled}";
drv_pch_config_bool_19 = Error (4) "{0} was {1:disabled|enabled} in PCH file{2:} but is currently {3:disabled|enabled}";
drv_pch_config_value = Error (2) "{0} differs in precompiled file '{1}' vs. current file";
drv_pch_config_value_19 = Error (2) "{0} differs in PCH file{1:} vs. current file";
drv_pch_corrupt = Fatal (1) "malformed or corrupted precompiled file: '{0}'";
drv_pch_corrupt_19 = Fatal (1) "malformed or corrupted AST file: '{0}'";
drv_pch_different_branch = Error (2) "PCH file built from a different branch ({0}) than the compiler ({1})";
// WP-1037: clang's `-include-pch <dir>` finds no acceptable PCH in it.
drv_pch_dir_no_pch = Error (1) "no suitable precompiled header file found in directory '{0}'";
drv_pch_file_modified = Fatal (3) "file '{0}' has been modified since the precompiled header '{1}' was built: {2}";
// WP-1037: clang's driver probe of `-include <h>` for `<h>.gch`.
drv_pch_ignoring_gch_dir = Warning [IgnoredGch] (1) "precompiled header directory '{0}' was ignored because it contains no clang PCH files";
drv_pch_ignoring_gch_file = Warning [IgnoredGch] (1) "precompiled header '{0}' was ignored because it is not a clang PCH file";
// WP-1397: the retired image path's option (spec/pch.md "Options").
drv_pch_image_ignored = Warning [OptionIgnored] (1) "'{0}' is ignored: the precompiled header snapshot replaced it";
drv_pch_invalid = Fatal (1) "file '{0}' is not a valid PCH file: file doesn't start with precompiled file magic";
drv_pch_invalid_19 = Fatal (1) "file '{0}' is not a valid precompiled PCH file: file doesn't start with AST file magic";
drv_pch_macro_def_differs = Error (4) "definition of macro '{0}' differs between the precompiled file '{1}' ('{2}') and the command line ('{3}')";
drv_pch_macro_def_differs_19 = Error (4) "definition of macro '{0}' differs between the precompiled header{1:} ('{2}') and the command line ('{3}')";
drv_pch_macro_def_undef = Error (3) "macro '{0}' was {1:defined|undef'd} in the precompiled file '{2}' but {1:undef'd|defined} on the command line";
drv_pch_macro_def_undef_19 = Error (3) "macro '{0}' was {1:defined|undef'd} in the precompiled header{2:} but {1:undef'd|defined} on the command line";
drv_pch_newer = Error (0) "PCH file uses a newer PCH format that cannot be read";
// WP-1037: a probed PCH for an `-include` that is not the first.
drv_pch_not_first_include = Warning (2) "precompiled header '{0}' was ignored because '{1}' is not first '-include'";
drv_pch_not_found = Fatal (1) "PCH file '{0}' not found: module file not found";
drv_pch_not_pch = Error (1) "input is not a PCH file: '{0}'";
drv_pch_older = Error (1) "PCH file '{0}' uses an older format that is no longer supported";
// WP-1392: `-fkiln-pch-snapshot=check` restores the snapshot and also
// replays the header, and compares the two.
drv_pch_snapshot_mismatch = Error (2) "the snapshot of precompiled header '{0}' differs from replaying the header: {1}";
// WP-1404: a PCH build whose prefix cannot be snapshotted (the PCH is
// written without the section; its consumers replay the header). Not
// promoted by a blanket `-Werror` (WP-1397), only by
// `-Werror=pch-snapshot-unused`.
drv_pch_snapshot_not_written = WarningNoWerror [PchSnapshotUnused] (2) "precompiled header '{0}' cannot carry a snapshot ({1}); its consumers process the header again";
// WP-1403: a snapshot the consumer cannot use for its configuration
// (the header is replayed). As `drv_pch_snapshot_not_written` under
// `-Werror`.
drv_pch_snapshot_unused = WarningNoWerror [PchSnapshotUnused] (2) "precompiled header '{0}' was built with a different configuration ({1}); the header is processed again";
drv_pch_target = Error (3) "precompiled file '{0}' was compiled for the target '{1}' but the current translation unit is being compiled for target '{2}'";
drv_pch_target_19 = Error (3) "PCH file{0:} was compiled for the target '{1}' but the current translation unit is being compiled for target '{2}'";
drv_pch_unreadable = Error (2) "unable to read PCH file {0}: '{1}'";
drv_precompile_not_module = Error (0) "--precompile requires a module interface or partition unit";
// WP-1744: clang `warn_drv_preprocessed_input_file_unused` (a module file under `-E` / `-M`).
drv_preprocessed_input_unused = Warning [UnusedCommandLineArgument] (1) "{0}: previously preprocessed input";
// WP-1633: clang `err_drv_incompatible_unwindlib` (kiln links with libgcc).
drv_rtlib_requires_unwindlib = Error (0) "--rtlib=libgcc requires --unwindlib=libgcc";
// WP-982: kiln-scan-deps (spec/modules.md §11.9).
drv_scan_one_job = Error (1) "unable to handle compilation, expected exactly one compiler job in '{0}'";
// WP-1138: clang `SanitizerArgs::addArgs`, `-fsanitize=memtag-stack` on
// AArch64 without the `mte` target feature.
drv_stack_tagging_requires_hardware_feature = Error (0) "'-fsanitize=memtag-stack' requires hardware support (+memtag). For Armv8 or Armv9, try compiling with -march=armv8a+memtag or -march=armv9a+memtag";
drv_treating_input_as_cxx = Warning [Deprecated] (2) "treating '{0}' input as '{1}' when in C++ mode, this behavior is deprecated";
drv_unable_to_execute = Error (1) "unable to execute command: Executable \"{0}\" doesn't exist!";
drv_unknown_argument = Error (1) "unknown argument: '{0}'";
drv_unknown_argument_suggest = Error (2) "unknown argument '{0}'; did you mean '{1}'?";
// WP-605: a recognised GCC/clang flag kiln deliberately does not implement.
drv_unsupported_flag = Error (1) "'{0}' is not supported by kiln";
drv_unsupported_fpatchable_function_entry_argument = Error (0) "the second argument of '-fpatchable-function-entry' must be smaller than the first argument";
// WP-469: `-msve-vector-bits=` off AArch64.
drv_unsupported_opt_for_target = Error (2) "unsupported option '{0}' for target '{1}'";
drv_unsupported_option_argument = Error (2) "unsupported argument '{1}' to option '{0}'";
// WP-1411: `-mtls-dialect=` with a value the target lacks.
drv_unsupported_option_argument_for_target = Error (3) "unsupported argument '{1}' to option '{0}' for target '{2}'";
drv_unsupported_target = Error (1) "unsupported target '{0}' (kiln supports aarch64 and x86_64 Linux)";
// WP-3900: `KILN_DECL_ORDER_VERIFY=1`, the declaration-order checker
// (spec/ast.md §4.6): one error per violation.
drv_verify_decl_order = Error (1) "kiln internal check failed (KILN_DECL_ORDER_VERIFY): {0}";
// WP-5619: `KILN_VERIFY_HELD_VARS=1`, the held-variable check
// (spec/ast.md §5.1): one error per violation, at the variable.
drv_verify_held_vars = Error (1) "kiln internal check failed (KILN_VERIFY_HELD_VARS): {0}";
// WP-5596: `KILN_VERIFY_LEXICAL_LISTS=1`, the lexical list check
// (spec/ast.md §6.1): one error per class or enumeration that is not in
// exactly one lexical list at its point of declaration.
drv_verify_lexical_lists = Error (1) "kiln internal check failed (lexical lists): {0}";
// WP-5141: `KILN_VERIFY_ODR_USES=1`, the odr-use record check
// (spec/ast.md §29.6.10): one error per entity a definition (V1) or the
// module (V2) uses while the query answers `NotUsed`.
drv_verify_odr_uses = Error (1) "kiln internal check failed (odr-use records): {0}";
drv_verify_prefix_spelling = Note (0) "-verify prefixes must start with a letter and contain only alphanumeric characters, hyphens, and underscores";
// WP-3281: `-fkiln-verify-subst-failed`, the silent-failure checker
// (spec/ast.md §4.1): one error per violation.
drv_verify_subst_failed = Error (1) "kiln internal check failed (-fkiln-verify-subst-failed): {0}";
// WP-3866: the written-reference range check (spec/ast.md §18.2.1): one
// error per entry whose range breaks the contract.
drv_verify_written_refs = Error (1) "kiln internal check failed (written-reference ranges): {0}";

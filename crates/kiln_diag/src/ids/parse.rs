// Diagnostic ids `parse_*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

// WP-1466: clang err_access_decl / warn_access_decl_deprecated ([class.access.dcl], C++98).
parse_access_decl = Error (0) "ISO C++11 does not allow access declarations; use using declarations instead";
parse_access_decl_deprecated = Warning [Deprecated] (0) "access declarations are deprecated; use using declarations instead";
parse_address_of_label_outside_fn = Error (0) "use of address-of-label extension outside of a function body";
parse_annotation_mixed = Error (0) "an attribute-specifier cannot mix annotations and attributes";
parse_anon_bitfield_member_init = Error (0) "anonymous bit-field cannot have a default member initializer";
parse_array_qual_not_outermost = Error (0) "type qualifier used in non-outermost array type derivation";
parse_array_qual_outside_prototype = Error (0) "type qualifier used in array declarator outside of function prototype";
parse_array_star_outside_prototype = Error (0) "star modifier used outside of function prototype";
parse_array_static_not_outermost = Error (0) "'static' used in non-outermost array type derivation";
parse_array_static_outside_prototype = Error (0) "'static' used in array declarator outside of function prototype";
parse_asm_duplicate_qual = Error (1) "duplicate asm qualifier '{0}'";
parse_asm_expected_string = Error (0) "expected string literal or parenthesized constant expression in 'asm'";
parse_asm_expected_string_19 = Error (0) "expected string literal in 'asm'";
parse_asm_qualifier_ignored = Error (0) "expected 'volatile', 'inline', 'goto', or '('";
parse_asm_string_kind = Error (1) "cannot use {0:unicode|wide|an empty} string literal in 'asm'";
parse_assume_attr_expects_cond_expr = Error (1) "use of this expression in an '{0}' attribute requires parentheses";
parse_attribute_forbids_arguments = Error (1) "attribute '{0}' cannot have an argument list";
parse_attribute_forbids_ellipsis = Error (1) "attribute '{0}' cannot be used as an attribute pack";
parse_attribute_ignored = Warning [IgnoredAttributes] (1) "'{0}' attribute ignored";
parse_attribute_pack_not_supported = Error (1) "attribute '{0}' does not support argument pack expansion";
// WP-1852: clang err_attribute_requires_arguments (`[[deprecated()]]`).
parse_attribute_requires_arguments = Error (1) "parentheses must be omitted if '{0}' attribute's argument list is empty";
parse_attribute_requires_string = Error (1) "expected string literal as argument of '{0}' attribute";
parse_attribute_wrong_arg_count = Error (2) "'{0}' attribute takes {1:no arguments|one argument}";
parse_attributes_misplaced = Error (0) "misplaced attributes; expected attributes here";
parse_attributes_not_allowed = Error (0) "an attribute list cannot appear here";
parse_attributes_on_namespace_alias = Error (0) "attributes cannot be specified on namespace alias";
// WP-4306: clang `ParseAvailabilityAttribute` / `ParseVersionTuple`.
parse_availability_and_unavailable = Warning [Availability] (0) "'unavailable' availability overrides all other availability information";
parse_availability_expected_change = Error (0) "expected 'introduced', 'deprecated', or 'obsoleted'";
parse_availability_expected_environment = Error (0) "expected an environment name, e.g., 'compute'";
parse_availability_expected_message = Error (0) "expected string literal for optional message in 'availability' attribute";
parse_availability_expected_platform = Error (0) "expected a platform name, e.g., 'macos'";
parse_availability_expected_version = Error (0) "expected a version of the form 'major[.minor[.subminor]]'";
parse_availability_redundant = Error (1) "redundant {0} availability change; only the last specified change will be used";
parse_availability_separators = Warning [Availability] (0) "use same version number separators '_' or '.'; as in 'major[.minor[.subminor]]'";
parse_availability_unknown_change = Error (1) "{0} is not an availability stage; use 'introduced', 'deprecated', or 'obsoleted'";
parse_availability_zero_version = Error (0) "version number must have non-zero major, minor, or sub-minor version";
parse_bad_pure_specifier = Error (0) "initializer on function does not look like a pure-specifier";
parse_bit_int_extension = Extension [BitIntExtension] (0) "'_BitInt' in C++ is a Clang extension";
parse_c11_feature = Extension [C11Extensions] (1) "'{0}' is a C11 extension";
parse_c11_generic = Extension [C11Extensions] (0) "'_Generic' is a C11 extension";
parse_c11_noreturn = Extension [C11Extensions] (0) "'_Noreturn' is a C11 extension";
parse_c2y_generic_with_type_arg = Extension [C2yExtensions] (0) "passing a type argument as the first operand to '_Generic' is a C2y extension";
parse_c99_array_usage_cxx = Error (1) "{0:qualifier in|static} array size is a C99 feature, not permitted in C++";
parse_c99_complex = Extension [C99Extensions] (0) "'_Complex' is a C99 extension";
parse_c99_feature = Extension [C99Extensions] (1) "'{0}' is a C99 extension";
parse_c_empty_initializer = Extension [C23Extensions] (0) "use of an empty initializer is a C23 extension";
parse_capture_default_first = Error (0) "capture default must be first";
parse_class_on_template_template_param = Error (1) "template template parameter requires {0} after the parameter list";
parse_concept_has_constraints = Error (0) "concept cannot have associated constraints";
parse_concept_legacy_bool = Error (0) "ISO C++ does not permit the 'bool' keyword after 'concept'";
parse_consteval_block_cxx26 = Error (0) "consteval blocks are only supported in C++26";
parse_contract_attribute_ignored = Warning [IgnoredAttributes] (1) "attributes are ignored on {0:'contract_assert'|function contract specifiers}";
parse_ctor_init_missing_comma = Error (0) "missing ',' between base or member initializers";
parse_cxx11_attr_placement = ExtWarn [CxxAttributeExtension] (0) "ISO C++ does not allow an attribute list to appear here";
parse_decltype_auto_ext = ExtWarn [Cxx14Extensions] (0) "'decltype(auto)' type specifier is a C++14 extension";
parse_decltype_auto_invalid = Error (0) "'decltype(auto)' not allowed here";
parse_decomp_decl_empty = ExtWarn [EmptyDecomposition] (0) "ISO C++17 does not allow a structured binding group to be empty";
parse_decomp_decl_empty_19 = ExtWarn [EmptyDecomposition] (0) "ISO C++17 does not allow a decomposition group to be empty";
parse_default_arg_unparsed = Error (0) "unexpected end of default argument expression";
parse_default_delete_in_multiple_declaration = Error (1) "'= {0}' is a function definition and must occur in a standalone declaration";
parse_default_special_members = Error (1) "only special member functions {0:|and comparison operators }may be defaulted";
parse_default_template_template_param_not_template = Error (0) "default template argument for a template template parameter must be a class template";
parse_deleted_non_function = Error (0) "only functions can have deleted definitions";
parse_deprecated_missing_comma_before_ellipsis = Warning [DeprecatedMissingCommaVariadicParameter] (0) "declaration of a variadic function without a comma before '...' is deprecated";
parse_destructor_tilde_identifier = Error (0) "expected a class name after '~' to name a destructor";
parse_dup_virtual_base = Error (0) "duplicate 'virtual' in base specifier";
parse_duplicate_class_virt_specifier = Error (1) "class already marked '{0}'";
parse_duplicate_decl_spec = ExtWarn [DuplicateDeclSpecifier] (1) "duplicate '{0}' declaration specifier";
parse_duplicate_default_assoc = Error (0) "duplicate default generic association";
parse_duplicate_virt_specifier = Error (1) "class member already marked '{0}'";
parse_ellipsis_first_param = Error (0) "ISO C requires a named parameter before '...'";
parse_empty_parens_vexing = Warning [VexingParse] (0) "empty parentheses interpreted as a function declaration";
parse_empty_translation_unit = Extension [EmptyTranslationUnit] (0) "ISO C requires a translation unit to contain at least one declaration";
parse_except_spec_unparsed = Error (0) "unexpected end of exception specification";
parse_expected = Error (1) "expected {0}";
parse_expected_after = Error (2) "expected {1} after {0}";
parse_expected_capture = Error (0) "expected variable name or 'this' in lambda capture list";
parse_expected_catch = Error (0) "expected catch";
parse_expected_class_name = Error (0) "expected class name";
parse_expected_comma_or_rsquare = Error (0) "expected ',' or ']' in lambda capture list";
parse_expected_expression = Error (0) "expected expression";
parse_expected_fn_body = Error (0) "expected function body after function declarator";
parse_expected_fold_operator = Error (0) "expected a foldable binary operator in fold expression";
parse_expected_ident_or_lparen = Error (0) "expected identifier or '('";
parse_expected_init_in_condition = Error (0) "variable declaration in condition must have an initializer";
parse_expected_init_in_condition_lparen = Error (0) "variable declaration in condition cannot have a parenthesized initializer";
parse_expected_lambda_body = Error (0) "expected body of lambda expression";
parse_expected_lbrace_after_base = Error (0) "expected '{{' after base class list";
// WP-1740: clang `err_expected_less_after` (`template<> template void
// f();`: a template head with no parameter list).
parse_expected_less_after = Error (1) "expected '<' after '{0}'";
parse_expected_lparen_after_type = Error (0) "expected '(' for function-style cast or type construction";
parse_expected_member_name = Error (0) "expected member name or ';' after declaration specifiers";
parse_expected_member_or_base_name = Error (0) "expected class member or base class name";
parse_expected_name_of_pack = Error (0) "expected the name of a parameter pack";
parse_expected_namespace_name = Error (0) "expected namespace name";
parse_expected_qualified_after_typename = Error (0) "expected a qualified name after 'typename'";
parse_expected_semi_after_expr = Error (0) "expected ';' after expression";
parse_expected_semi_after_stmt = Error (1) "expected ';' after {0} statement";
parse_expected_semi_decl_list = Error (0) "expected ';' at end of declaration list";
parse_expected_semi_declaration = Error (0) "expected ';' at end of declaration";
parse_expected_semi_toplevel = Error (0) "expected ';' after top level declarator";
parse_expected_star_this_capture = Error (0) "expected 'this' following '*' in lambda capture list";
parse_expected_string_literal = Error (0) "expected string literal for diagnostic message in static_assert";
parse_expected_string_literal_in = Error (1) "expected string literal in {0}";
parse_expected_template = Error (0) "expected template";
parse_expected_template_param = Error (0) "expected template parameter";
parse_expected_type = Error (0) "expected a type";
parse_expected_unqualified_id = Error (0) "expected unqualified-id";
parse_expected_while = Error (0) "expected 'while' in do/while loop";
parse_explicit_instantiation_with_definition = Error (0) "explicit template instantiation cannot have a definition; if this definition is meant to be an explicit specialization, add '<>' after the 'template' keyword";
parse_explicit_object_pre_cxx23 = Error (0) "explicit object parameters are incompatible with C++ standards before C++2b";
parse_ext_alias_in_init_statement = ExtWarn [Cxx23Extensions] (0) "alias declaration in this context is a C++23 extension";
parse_ext_annotations = ExtWarn [Cxx26Extensions] (0) "annotations are a C++26 extension";
parse_ext_binding_pack = ExtWarn [Cxx26Extensions] (0) "structured binding packs are a C++2c extension";
parse_ext_concept_template_param = Error (0) "concept template parameter is a C++2c extension";
parse_ext_constexpr_if = ExtWarn [Cxx17Extensions] (0) "constexpr if is a C++17 extension";
parse_ext_constexpr_on_lambda = ExtWarn [Cxx17Extensions] (0) "'constexpr' on lambda expressions is a C++17 extension";
parse_ext_decl_attrs_on_lambda = ExtWarn [Cxx23LambdaAttributes] (0) "an attribute specifier sequence in this position is a C++23 extension";
// WP-1645: clang ext_enumerator_list_comma_cxx ([dcl.enum]/1, C++11).
parse_ext_enumerator_list_comma = Extension [Cxx11Extensions] (0) "commas at the end of enumerator lists are a C++11 extension";
// WP-1471: clang ext_equals_this_lambda_capture_cxx20 ([expr.prim.lambda.capture]/2, P0409R2).
parse_ext_equals_this_lambda_capture = ExtWarn [Cxx20Extensions] (0) "explicit capture of 'this' with a capture default of '=' is a C++20 extension";
parse_ext_expansion_statements = ExtWarn [Cxx26Extensions] (0) "expansion statements are a C++26 extension";
parse_ext_expansion_stmt_body_attr = Extension [ExpansionStmtMissingBraces] (0) "ISO C++ forbids attributes before the compound statement of an expansion statement";
parse_ext_expansion_stmt_body_not_compound_stmt = Extension [ExpansionStmtMissingBraces] (0) "ISO C++ requires the body of an expansion statement to be a compound statement";
// WP-1645: clang ext_extra_semi with AfterMemberFunctionDefinition, two or more `;`; only before C++11 here.
parse_ext_extra_semi_after_mem_fn_def = Extension [ExtraSemi] (0) "extra ';' after member function definition";
// WP-1645: clang ext_extra_semi_cxx11 ([dcl.pre]/1 empty-declaration, C++11).
parse_ext_extra_semi_cxx11 = Extension [Cxx11ExtraSemi] (0) "extra ';' outside of a function is a C++11 extension";
// WP-1645: clang ext_extra_semi with InsideStruct; only before C++11 here (GCC: C++11 allows it).
parse_ext_extra_semi_in_class = Extension [ExtraSemi] (1) "extra ';' inside a {0}";
parse_ext_for_range_init_stmt = ExtWarn [Cxx20Extensions] (0) "range-based for loop initialization statements are a C++20 extension";
// WP-1471: clang ext_init_capture_pack ([expr.prim.lambda.capture]/1, P0780R2).
parse_ext_init_capture_pack = ExtWarn [Cxx20Extensions] (0) "initialized lambda pack captures are a C++20 extension";
parse_ext_int_deprecated = Warning [DeprecatedType] (0) "'_ExtInt' is deprecated; use '_BitInt' instead";
parse_ext_lambda_missing_parens = ExtWarn [Cxx23Extensions] (0) "lambda without a parameter clause is a C++23 extension";
// WP-1471: clang ext_lambda_template_parameter_list ([expr.prim.lambda.general]/1, P0428R2).
parse_ext_lambda_template_parameter_list = ExtWarn [Cxx20Extensions] (0) "explicit template parameter list for lambdas is a C++20 extension";
// WP-1630: clang ext_implicit_typename ([temp.res.general]/4, P0634R3) before C++20; clang 19 words it as `_19`.
parse_ext_missing_typename = ExtWarn [Cxx20Extensions] (1) "missing 'typename' prior to dependent type name '{0}' is a C++20 extension";
parse_ext_missing_typename_19 = ExtWarn [Cxx20Extensions] (1) "missing 'typename' prior to dependent type name {0}; implicit 'typename' is a C++20 extension";
parse_ext_namespace_post_name_attributes = Extension (0) "an attribute list cannot appear here";
// WP-1645: clang ext_nonstatic_member_init ([class.mem.general], C++11 N2756).
parse_ext_nonstatic_member_init = ExtWarn [Cxx11Extensions] (0) "default member initializer for non-static data member is a C++11 extension";
parse_ext_pack_indexing = ExtWarn [Cxx26Extensions] (0) "pack indexing is a C++2c extension";
parse_ext_static_assert_user_message = ExtWarn [Cxx26Extensions] (0) "'static_assert' with a user-generated message is a C++26 extension";
parse_ext_using_attribute_ns = ExtWarn [Cxx17Extensions] (0) "default scope specifier for attributes is a C++17 extension";
parse_ext_variable_template_template_param = Error (0) "variable template template parameter is a C++2c extension";
parse_ext_variadic_friend = ExtWarn [Cxx26Extensions] (0) "variadic 'friend' declarations are a C++2c extension";
parse_extraneous_closing_brace = Error (0) "extraneous closing brace ('}}')";
parse_extraneous_token_before_semi = Error (1) "extraneous '{0}' before ';'";
parse_fold_operand_not_cast = Error (0) "expression not permitted as operand of fold expression";
parse_fold_operator_mismatch = Error (0) "operators in fold expression must be the same";
parse_for_range_expected_decl = Error (0) "for range declaration must declare a variable";
parse_for_range_identifier = Error (0) "range-based for loop requires type for loop variable";
parse_friend_decl_defines_type = Error (0) "cannot define a type in a friend declaration";
parse_friend_decl_spec = Error (1) "'{0}' is invalid in friend declarations";
parse_function_definition_not_allowed = Error (0) "function definition is not allowed here";
parse_gnu_address_of_label = Extension [GnuLabelAsValue] (0) "use of GNU address-of-label extension";
parse_gnu_auto_type = Extension [GnuAutoType] (0) "'__auto_type' is a GNU extension";
parse_gnu_case_range = Extension [GnuCaseRange] (0) "case ranges are a GNU extension";
parse_gnu_case_range_19 = Extension [GnuCaseRange] (0) "use of GNU case range extension";
parse_gnu_conditional_expr = Extension [GnuConditionalOmittedOperand] (0) "use of GNU ?: conditional expression extension, omitting middle operand";
parse_gnu_indirect_goto = Extension [GnuLabelAsValue] (0) "use of GNU indirect-goto extension";
parse_gnu_old_style_field_designator = ExtWarn [GnuDesignator] (0) "use of GNU old-style field designator extension";
parse_incomplete_array_member_init = Error (0) "array bound cannot be deduced from a default member initializer";
parse_init_list_bin_op = Error (2) "initializer list cannot be used on the {0:left|right} hand side of operator '{1}'";
parse_invalid_decl_spec_combination = Error (1) "cannot combine with previous '{0}' declaration specifier";
// clang `ext_keyword_as_ident`: a revertible trait keyword reverted to an
// identifier (spec/parse.md §1; WP-1505)
parse_keyword_as_ident = Warning [KeywordCompat] (1) "keyword '{0}' will be made available as an identifier for the remainder of the translation unit";
parse_lambda_after_delete = Error (0) "'[]' after delete interpreted as 'delete[]'; add parentheses to treat this as a lambda-expression";
parse_lambda_decl_specifier_repeated = Error (1) "{0} cannot appear multiple times in a lambda declarator";
parse_literal_operator_string_not_empty = Error (0) "string literal after 'operator' must be '\"\"'";
parse_literal_operator_string_prefix = Error (0) "string literal after 'operator' cannot have an encoding prefix";
parse_long_long_long = Error (0) "'long long long' is invalid";
parse_misplaced_ellipsis_in_declaration = Error (1) "'...' must {0:immediately precede declared identifier|be innermost component of anonymous pack declaration}";
parse_misplaced_ellipsis_vararg = Warning [AmbiguousEllipsis] (1) "'...' in this location creates a C-style varargs function{0:, not a function parameter pack|}";
parse_missing_dependent_template_kw = Error (1) "use 'template' keyword to treat '{0}' as a dependent template name";
parse_missing_template_arg_list_after_template_kw = WarningError [MissingTemplateArgListAfterTemplateKw] (0) "a template argument list is expected after a name prefixed by the template keyword";
parse_missing_type_specifier = Error (0) "a type specifier is required for all declarations";
parse_missing_typename = Error (1) "missing 'typename' prior to dependent type name '{0}'";
parse_ms_attributes_not_enabled = Error (0) "'__declspec' attributes are not enabled; use '-fdeclspec' or '-fms-extensions' to enable support for __declspec attributes";
parse_multiple_template_declarators = Error (1) "{0:a template declaration|an explicit template specialization|an explicit template instantiation} can only {0:declare|declare|instantiate} a single entity";
parse_namespace_nonnamespace_scope = Error (0) "namespaces can only be defined in global or namespace scope";
// WP-3856: clang err_inline_nested_namespace_definition ([namespace.def.general]/1).
parse_nested_namespace_inline = Error (0) "nested namespace definition cannot be 'inline'";
parse_nested_namespaces_with_attributes = Error (0) "attributes cannot be specified on a nested namespace definition";
parse_numeric_udl = Error (0) "numeric literal with user-defined suffix cannot be used here";
parse_only_constructors_take_base_inits = Error (0) "only constructors take base initializers";
parse_paren_sizeof_parameter_pack = Error (1) "missing parentheses around the size of parameter pack '{0}'";
parse_postfix_after_unary_requires_parens = Error (1) "expression cannot be followed by a postfix {0} operator; add parentheses";
parse_pragma_align_expected_equal = Warning [IgnoredPragmas] (1) "expected '=' following '#pragma {0}' - ignored";
parse_pragma_align_invalid_option = Warning [IgnoredPragmas] (1) "invalid alignment option in '#pragma {0}' - ignored";
parse_pragma_attribute_duplicate_subject = Error (1) "duplicate attribute subject matcher '{0}'";
parse_pragma_attribute_expected_attribute = Error (0) "expected an attribute after '('";
parse_pragma_attribute_expected_attribute_name = Error (0) "expected identifier that represents an attribute name";
parse_pragma_attribute_expected_attribute_syntax = Error (0) "expected an attribute that is specified using the GNU, C++11 or '__declspec' syntax";
parse_pragma_attribute_expected_period = Error (1) "expected '.' after pragma attribute namespace '{0}'";
parse_pragma_attribute_expected_push_pop_paren = Error (0) "expected 'push', 'pop', or '(' after '#pragma clang attribute'";
parse_pragma_attribute_expected_subject_identifier = Error (0) "expected an identifier that corresponds to an attribute subject rule";
parse_pragma_attribute_expected_subject_sub_identifier = Error (2) "expected an identifier that corresponds to an attribute subject matcher sub-rule; '{0}' matcher {1}";
parse_pragma_attribute_extra_tokens_after_attribute = Error (0) "extra tokens after attribute in a '#pragma clang attribute push'";
parse_pragma_attribute_invalid_argument = Error (1) "unexpected argument '{0}' to '#pragma clang attribute'; expected 'push' or 'pop'";
parse_pragma_attribute_invalid_subject_set_specifier = Error (0) "expected attribute subject set specifier 'apply_to'";
parse_pragma_attribute_namespace_on_attribute = Error (0) "namespace can only apply to 'push' or 'pop' directives";
parse_pragma_attribute_unknown_subject_rule = Error (1) "unknown attribute subject rule '{0}'";
parse_pragma_attribute_unknown_subject_sub_rule = Error (4) "{0:invalid use of|unknown} attribute subject matcher sub-rule '{1}'; '{2}' matcher {3}";
parse_pragma_attribute_unsupported_attribute = Error (1) "attribute '{0}' is not supported by '#pragma clang attribute'";
parse_pragma_clang_section_expected_equal = Error (1) "expected '=' following '#pragma clang section {0}'";
parse_pragma_clang_section_expected_kind = Error (1) "expected one of [bss|data|rodata|text|relro] section kind in '#pragma {0}'";
parse_pragma_comment_ignored = Warning [IgnoredPragmas] (1) "'#pragma comment {0}' ignored";
parse_pragma_comment_malformed = Error (0) "pragma comment requires parenthesized identifier and optional string";
parse_pragma_comment_unknown_kind = Error (0) "unknown kind of pragma comment";
// WP-1744: clang `err_setting_eval_method_used_in_unsafe_context`.
parse_pragma_eval_method_unsafe = Error (2) "{0:'#pragma clang fp eval_method'|option 'ffp-eval-method'} cannot be used with {1:option 'fapprox-func'|option 'mreassociate'|option 'freciprocal'|option 'ffp-eval-method'|'#pragma clang fp reassociate'|'#pragma clang fp reciprocal'}";
parse_pragma_expected_identifier = Warning [IgnoredPragmas] (1) "expected identifier in '#pragma {0}' - ignored";
parse_pragma_expected_lparen = Warning [IgnoredPragmas] (1) "missing '(' after '#pragma {0}' - ignoring";
parse_pragma_expected_rparen = Warning [IgnoredPragmas] (1) "missing ')' after '#pragma {0}' - ignoring";
parse_pragma_extra_tokens = Warning [IgnoredPragmas] (1) "extra tokens at end of '#pragma {0}' - ignored";
parse_pragma_fenv_round_not_supported = Warning [UnknownPragmas] (0) "pragma STDC FENV_ROUND is not supported";
parse_pragma_fenv_round_unknown_mode = Warning [IgnoredPragmas] (0) "invalid or unsupported rounding mode in '#pragma STDC FENV_ROUND' - ignored";
parse_pragma_file_or_compound_scope = Error (1) "'#pragma {0}' can only appear at file scope or at the start of a compound statement";
parse_pragma_float_control_malformed = Error (0) "pragma float_control is malformed; use 'float_control({{push|pop}})' or 'float_control({{precise|except}}, {{on|off}} [,push])'";
parse_pragma_float_control_pop_failed = Warning [IgnoredPragmas] (0) "#pragma float_control(pop, ...) failed: stack empty";
parse_pragma_float_control_scope = Error (0) "'#pragma float_control push/pop' can only appear at file or namespace scope or within a language linkage specification";
// WP-1744: clang `err_pragma_fenv_requires_precise`,
// `err_pragma_fc_except_requires_precise`,
// `err_pragma_fc_noprecise_requires_noexcept`,
// `err_pragma_fc_noprecise_requires_nofenv`.
parse_pragma_fp_illegal = Error (2) "'#pragma {0}' is illegal when {1}";
parse_pragma_fp_invalid_argument = Error (3) "unexpected argument '{0}' to '#pragma clang fp {1}'; expected {2}";
parse_pragma_fp_invalid_option = Error (2) "{0:invalid|missing} option{1}; expected 'contract', 'reassociate', 'reciprocal', or 'exceptions'";
parse_pragma_invalid_action = Warning [IgnoredPragmas] (1) "unknown action for '#pragma {0}' - ignored";
parse_pragma_invalid_keyword = Error (1) "invalid argument; expected {0}";
parse_pragma_loop_invalid_option = Error (2) "{0:invalid|missing} option{1}; expected vectorize, vectorize_width, interleave, interleave_count, unroll, unroll_count, pipeline, pipeline_initiation_interval, vectorize_predicate, or distribute";
parse_pragma_loop_invalid_vectorize_option = Error (0) "vectorize_width loop hint malformed; use vectorize_width(X, fixed) or vectorize_width(X, scalable) where X is an integer, or vectorize_width('fixed' or 'scalable')";
parse_pragma_loop_missing_argument = Error (1) "missing argument; expected {0}";
parse_pragma_max_tokens_expected_int = Error (1) "expected an integer argument in '#pragma clang {0}'";
parse_pragma_max_tokens_missing_arg = Error (1) "missing argument to '#pragma clang {0}'; expected integer";
parse_pragma_misplaced_in_decl = Error (1) "this pragma cannot appear in {0} declaration";
parse_pragma_ms_struct_malformed = Warning [IgnoredPragmas] (0) "incorrect use of '#pragma ms_struct on|off' - ignored";
parse_pragma_optimize_extra_arg = Error (1) "unexpected extra argument '{0}' to '#pragma clang optimize'";
parse_pragma_optimize_invalid_arg = Error (1) "unexpected argument '{0}' to '#pragma clang optimize'; expected 'on' or 'off'";
parse_pragma_optimize_missing_arg = Error (0) "missing argument to '#pragma clang optimize'; expected 'on' or 'off'";
parse_pragma_options_expected_align = Warning [IgnoredPragmas] (0) "expected 'align' following '#pragma options' - ignored";
parse_pragma_pack_malformed = Warning [IgnoredPragmas] (0) "expected integer or identifier in '#pragma pack' - ignored";
parse_pragma_stdc_expected_eod = ExtWarn [UnknownPragmas] (0) "expected end of directive in pragma";
parse_pragma_stdc_on_off = ExtWarn [UnknownPragmas] (0) "expected 'ON' or 'OFF' or 'DEFAULT' in pragma";
parse_pragma_stdc_unknown = ExtWarn [UnknownPragmas] (0) "unknown pragma in STDC namespace";
parse_pragma_unused_expected_punc = Warning [IgnoredPragmas] (0) "expected ')' or ',' in '#pragma unused'";
parse_pragma_unused_expected_var = Warning [IgnoredPragmas] (0) "expected '#pragma unused' argument to be a variable name";
parse_requires_clause_needs_parens = Error (0) "parentheses are required around this expression in a requires clause";
// WP-1471: clang err_requires_expr_expected_type_constraint ([expr.prim.req.compound]/1).
parse_requires_expr_expected_type_constraint = Error (0) "expected concept name with optional arguments";
// [temp.names]/1, [expr.prim.splice] (WP-830): a splice used as a whole
// template-argument must be parenthesized or prefixed with `typename`/`template`.
parse_sizeof_parameter_pack = Error (0) "expected parenthesized parameter pack name in 'sizeof...' expression";
parse_splice_template_arg_unparenthesized = Error (0) "unparenthesized splice expression cannot be used as a template argument";
parse_static_inline_explicit_inst_ignored = Warning [StaticInlineExplicitInstantiation] (1) "ignoring '{0:static|inline}' keyword on explicit template instantiation";
parse_static_lambda_captures = Error (0) "a static lambda cannot have any captures";
parse_static_mutable_lambda = Error (0) "lambda cannot be both mutable and static";
parse_stmt_expr_in_default_arg = Error (0) "default argument may not use a GNU statement expression";
parse_template_args_expected_gt = Error (0) "expected '>'";
parse_template_defn_explicit_instantiation = Error (1) "{0:function|class|variable} cannot be defined in an explicit instantiation; if this declaration is meant to be a {0:function|class|variable} definition, remove the 'template' keyword";
parse_template_export_unsupported = Warning (0) "exported templates are unsupported";
parse_template_kw_in_destructor = Error (0) "'template' keyword not permitted in destructor name";
parse_template_kw_missing = Error (1) "missing 'template' keyword prior to dependent template name '{0}'";
parse_template_template_param_typename = ExtWarn [Cxx17Extensions] (0) "template template parameter using 'typename' is a C++17 extension";
parse_templated_using_directive_declaration = Error (1) "cannot template a using {0:directive|declaration}";
parse_this_captured_by_reference = Error (0) "'this' cannot be captured by reference";
// WP-1645: clang err_two_right_angle_brackets_need_space (C++03 [temp.names]/3).
parse_two_right_angle_brackets_need_space = Error (0) "a space is required between consecutive right angle brackets (use '> >')";
parse_typename_constexpr = Error (1) "type name does not allow {0} specifier to be specified";
parse_typename_function_spec = Error (0) "type name does not allow function specifier to be specified";
parse_typename_storage_class = Error (0) "type name does not allow storage class to be specified";
parse_unexpected_template_in_unqualified_id = Error (0) "'template' keyword not permitted here";
parse_unknown_attribute = Warning [UnknownAttributes] (1) "unknown attribute '{0}' ignored";
parse_unspecified_size_with_static = Error (0) "'static' may not be used without an array size";
parse_unspecified_vla_size_with_static = Error (0) "'static' may not be used with an unspecified variable length array size";
parse_unsupported = Error (1) "{0} is not supported yet";
parse_using_attribute_ns_conflict = Error (0) "attribute with scope specifier cannot follow default scope specifier";
parse_using_decl_destructor = Error (0) "using declaration cannot refer to a destructor";
parse_using_enum_requires_name = Error (0) "using enum requires an enum or typedef name";
parse_using_namespace_in_class = Error (0) "'using namespace' is not allowed in classes";
parse_vexing_parse = Warning [VexingParse] (0) "parentheses were disambiguated as a function declaration";
parse_virt_specifier_outside_class = Error (1) "'{0}' specifier is not allowed outside a class definition";
parse_wrong_clang_attr_namespace = Warning [IgnoredAttributes] (0) "'__clang__' is a predefined macro name, not an attribute scope specifier; did you mean '_Clang' instead?";

// Diagnostic ids `sema_e*` to `sema_m*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

sema_early_catch_all = Error (0) "catch-all handler must come last";
sema_elaborated_enum_class = WarningError [ElaboratedEnumClass] (1) "reference to enumeration must use 'enum' not 'enum {0:class|struct}'";
sema_ellipsis_in_declarator_not_parameter = Error (0) "only function and template parameters can be parameter packs";
sema_empty_for_body = Warning [EmptyBody] (0) "for loop has empty body";
sema_empty_if_body = Warning [EmptyBody] (0) "if statement has empty body";
sema_empty_range_for_body = Warning [EmptyBody] (0) "range-based for loop has empty body";
sema_empty_switch_body = Warning [EmptyBody] (0) "switch statement has empty body";
sema_empty_while_body = Warning [EmptyBody] (0) "while loop has empty body";
// kiln-only (WP-5906, spec/sema.md §4.2): an `aligned` definition of
// an opaque enumeration whose alignment this unit has used already.
sema_enum_alignment_changed = Warning [EnumAlignmentChanged] (3) "definition of {0} changes its alignment from {1} to {2} after that alignment, or the layout of a class with a member of the type, was used";
sema_enum_bit_int_underlying = Error (1) "{0} is an invalid underlying type";
sema_enum_constant_in_bool_context = WarningOff [IntInBoolContext] (0) "converting the enum constant to a boolean";
sema_enum_explicit_instantiation = Error (0) "enumerations cannot be explicitly instantiated";
sema_enum_fixed_redecl_unfixed = Error (0) "enumeration previously declared with fixed underlying type";
sema_enum_invalid_underlying = Error (1) "non-integral type {0} is an invalid underlying type";
sema_enum_redeclare_type_mismatch = Error (2) "enumeration redeclared with different underlying type {0} (was {1})";
sema_enum_scoped_mismatch = Error (1) "enumeration previously declared with {0:non|}scoped underlying type";
sema_enum_template = Error (0) "enumeration cannot be a template";
sema_enum_unfixed_redecl_fixed = Error (0) "enumeration previously declared with nonfixed underlying type";
sema_enumerator_too_large = Error (2) "enumerator value {0} is not representable in the underlying type {1}";
sema_enumerator_wrapped = Error (0) "enumerator value is not representable in any integral type";
sema_exception_spec_in_typedef = Error (1) "exception specifications are not allowed in {0:typedefs|type aliases}";
sema_exception_spec_mismatch = Error (0) "exception specification in declaration does not match previous declaration";
sema_exception_spec_not_parsed = Error (0) "exception specification is not available until end of class definition";
sema_excess_initializers = Error (1) "excess elements in {0:array|vector|scalar|union|struct} initializer";
// C (clang `ext_excess_initializers`): the excess clauses are ignored.
sema_excess_initializers_c = ExtWarn [ExcessInitializers] (1) "excess elements in {0:array|vector|scalar|union|struct} initializer";
sema_excess_initializers_in_char_array = Error (0) "excess elements in char array initializer";
// C (clang `ext_excess_initializers_in_char_array_initializer`).
sema_excess_initializers_in_char_array_c = ExtWarn [ExcessInitializers] (0) "excess elements in char array initializer";
// WP-1795: clang 22 `warn_excess_precision_not_supported`
// (`DiagnosePrecisionLossInComplexDivision`, at the end of the
// translation unit): {0} 1 when more uses of the same wider type, or an
// earlier wider type, were found.
sema_excess_precision_not_supported = Warning [HigherPrecisionForComplexDivision] (1) "excess precision is requested but the target does not support excess precision which may result in observable differences in complex division behavior{0:|, additional uses where the requested higher precision cannot be honored were found but not diagnosed}";
sema_expansion_size_not_constant = Error (0) "expansion size is not a constant expression";
sema_expect_int = Error (1) "used type {0} where integer is required";
sema_expected_class_or_namespace = Error (1) "{0} is not a class, namespace, or enumeration";
sema_explicit_inst_after_spec_ignored = Warning [InstantiationAfterSpecialization] (1) "explicit instantiation of '{0}' that occurs after an explicit specialization has no effect";
sema_explicit_inst_ambiguous = Error (1) "partial ordering for explicit instantiation of '{0}' is ambiguous";
sema_explicit_inst_constexpr = Error (0) "explicit instantiation cannot be 'constexpr'";
sema_explicit_inst_declaration_after_definition = Error (0) "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')";
sema_explicit_inst_duplicate = Error (1) "duplicate explicit instantiation of '{0}'";
sema_explicit_inst_exception_spec_mismatch = Error (0) "exception specification in explicit instantiation does not match instantiated one";
sema_explicit_inst_inline = Error (0) "explicit instantiation cannot be 'inline'";
// [expr.prim.id.qual]/3 (clang `err_explicit_instantiation_must_be_global`).
sema_explicit_inst_must_be_global = Error (1) "explicit instantiation of '{0}' must occur at global scope";
// clang 22 `err_explicit_instantiation_no_candidate`: the matching member's
// constraints are not satisfied ([temp.explicit]/10, [over.match.viable]/3).
sema_explicit_inst_no_candidate = Error (1) "no viable candidate for explicit instantiation of '{0}'";
sema_explicit_inst_nontemplate_type = Error (1) "explicit instantiation of non-templated type '{0}'";
// [temp.explicit]/4 (clang `err_explicit_instantiation_nontemplate_member` /
// `err_explicit_instantiation_member_not_instantiation`).
sema_explicit_inst_not_instantiation = Error (2) "explicit instantiation refers to {0:member function|static data member} '{1}' that is not an instantiation";
sema_explicit_inst_not_known = Error (1) "explicit instantiation of '{0}' does not refer to a function template, variable template, member function, member class, or static data member";
// [expr.prim.id.qual]/3 (clang `err_explicit_instantiation_out_of_scope`).
sema_explicit_inst_out_of_scope = Error (2) "explicit instantiation of '{0}' not in a namespace enclosing '{1}'";
sema_explicit_inst_requires_name = Error (0) "explicit instantiation declaration requires a name";
// [dcl.stc]/1, [temp.explicit] (clang `err_explicit_instantiation_storage_class`).
sema_explicit_inst_storage_class = Error (0) "explicit instantiation cannot have a storage class";
sema_explicit_inst_undefined_func_template = Error (1) "explicit instantiation of undefined function template '{0}'";
sema_explicit_inst_undefined_member = Error (3) "explicit instantiation of undefined {0:member class|member function|static data member} '{1}' of class template '{2}'";
sema_explicit_inst_undefined_template = Error (1) "explicit instantiation of undefined template '{0}'";
sema_explicit_inst_undefined_var_template = Error (1) "explicit instantiation of undefined variable template '{0}'";
// C++11-C++20 [temp.explicit]/5 (clang `err_explicit_instantiation_unqualified_wrong_namespace`).
sema_explicit_inst_unqualified_wrong_namespace = Error (2) "explicit instantiation of '{0}' must occur in namespace '{1}'";
sema_explicit_non_ctor_or_conv = Error (0) "'explicit' can only be applied to a constructor or conversion function";
sema_explicit_non_function = Error (0) "'explicit' can only appear on non-static member functions";
sema_explicit_object_lambda_ambiguous_base = Error (2) "lambda {0} is inaccessible due to ambiguity:{1}";
sema_explicit_object_lambda_capture_type = Error (2) "invalid explicit object parameter type {0} in lambda with capture; the type must {1:be the same as, or derived from,|derive publicly from} the lambda";
sema_explicit_object_lambda_mutable = Error (0) "a lambda with an explicit object parameter cannot be mutable";
sema_explicit_object_param_ctor_dtor = Error (1) "an explicit object parameter cannot appear in a {0:constructor|destructor}";
sema_explicit_object_param_default = Error (0) "the explicit object parameter cannot have a default argument";
sema_explicit_object_param_nonmember = Error (2) "an explicit object parameter cannot appear in a {0:static|virtual|non-member} {1:function|lambda}";
sema_explicit_object_param_not_first = Error (1) "an explicit object parameter can only appear as the first parameter of the {0:function|lambda}";
sema_explicit_object_param_pack = Error (0) "the explicit object parameter cannot be a function parameter pack";
sema_explicit_object_param_qualifier = Error (1) "explicit object member function cannot have '{0}' qualifier";
sema_explicit_object_this = Error (0) "invalid use of 'this' in a function with an explicit object parameter";
sema_explicit_out_of_class = Error (0) "'explicit' can only be specified inside the class definition";
sema_explicit_spec_non_template = Error (3) "explicit {0:specialization|instantiation} of {1:non-|undeclared }template {2}";
sema_explicit_spec_storage_class = ExtWarn [ExplicitSpecializationStorageClass] (0) "explicit specialization cannot have a storage class";
sema_expr_not_cce = Error (1) "{0} is not a constant expression";
sema_expr_not_ice = Error (1) "expression is not an {0:integer|integral} constant expression";
sema_expr_not_ice_folded = Extension [GnuFoldingConstant] (1) "expression is not an {0:integer|integral} constant expression; folding it to a constant is a GNU extension";
sema_expr_not_string_literal = Error (0) "expression is not a string literal";
sema_ext_adl_only_template_id = ExtWarn [Cxx20Extensions] (0) "use of function template name with no prior declaration in function call with explicit template arguments is a C++20 extension";
sema_ext_alias_template_ctad = ExtWarn [Cxx20Extensions] (0) "class template argument deduction for alias templates is a C++20 extension";
sema_ext_decomp_decl = ExtWarn [Cxx17Extensions] (0) "structured binding declarations are a C++17 extension";
sema_ext_decomp_decl_19 = ExtWarn [Cxx17Extensions] (0) "decomposition declarations are a C++17 extension";
sema_ext_decomp_decl_spec = ExtWarn [Cxx20Extensions] (1) "structured binding declaration declared {0} is a C++20 extension";
sema_ext_decomp_decl_spec_19 = ExtWarn [Cxx20Extensions] (1) "decomposition declaration declared {0} is a C++20 extension";
sema_ext_defaulted_comparison = ExtWarn [Cxx20Extensions] (0) "defaulted comparison operators are a C++20 extension";
sema_ext_inline_variable = ExtWarn [Cxx17Extensions] (0) "inline variables are a C++17 extension";
// WP-1645: clang ext_nonclass_type_friend ([class.friend]/3, C++11).
sema_ext_nonclass_type_friend = ExtWarn [Cxx11Extensions] (1) "non-class friend type {0} is a C++11 extension";
sema_ext_placeholder_var = ExtWarn [Cxx26Extensions] (0) "placeholder variables are a C++2c extension";
// WP-1645: clang ext_templ_default_in_function_templ ([temp.param]/14, C++11).
sema_ext_templ_default_in_function_templ = ExtWarn [Cxx11Extensions] (0) "default template arguments for a function template are a C++11 extension";
// WP-1657: clang ext_template_arg_extra_parens ([temp.arg.nontype]/1, C++11).
sema_ext_template_arg_extra_parens = ExtWarn [Cxx11Extensions] (0) "parentheses around address non-type template argument are a C++11 extension";
// WP-1645: clang ext_template_arg_local_type ([temp.arg.type], C++11 N2657).
sema_ext_template_arg_local_type = ExtWarn [LocalTypeTemplateArgs] (1) "template argument uses local type {0}";
// WP-1645: clang ext_template_arg_unnamed_type ([temp.arg.type], C++11 N2657).
sema_ext_template_arg_unnamed_type = ExtWarn [UnnamedTypeTemplateArgs] (0) "template argument uses unnamed type";
// WP-1645: clang ext_unelaborated_friend_type ([class.friend]/3, C++11).
sema_ext_unelaborated_friend_type = ExtWarn [Cxx11Extensions] (2) "unelaborated friend declaration is a C++11 extension; specify '{0}' to befriend {1}";
// WP-1645: clang ext_variable_template ([temp.pre], C++14).
sema_ext_variable_template = ExtWarn [Cxx14Extensions] (0) "variable templates are a C++14 extension";
sema_ext_vector_component_exceeds_length = Error (1) "vector component access exceeds type {0}";
sema_ext_vector_component_name_illegal = Error (1) "illegal vector component name '{0}'";
sema_ext_vector_type_on_non_typedef = Error (0) "'ext_vector_type' attribute only applies to typedefs";
sema_extern_c_compat = Warning [ExternCCompat] (3) "{0:|empty }{1:struct|union} has size 0 in C, {2:size 1|non-zero size} in C++";
sema_extern_c_global_conflict = Error (2) "declaration of '{1}' {0:with C language linkage|in global scope} conflicts with declaration {0:in global scope|with C language linkage}";
sema_extern_def_in_header_unit = Error (0) "non-inline external definitions are not permitted in C++ header units";
sema_extern_init = Warning [ExternInitializer] (0) "'extern' variable has an initializer";
sema_extern_non_extern = Error (1) "extern declaration of '{0}' follows non-extern declaration";
sema_extraneous_template_params = Error (0) "extraneous template parameter list in template specialization or out-of-line template definition";
sema_falloff_nonvoid = Warning [ReturnType] (0) "non-void function does not return a value";
sema_falloff_nonvoid_coroutine = Warning [ReturnType] (0) "non-void coroutine does not return a value";
sema_falloff_nonvoid_coroutine_maybe = Warning [ReturnType] (0) "non-void coroutine does not return a value in all control paths";
sema_falloff_nonvoid_lambda = Warning [ReturnType] (0) "non-void lambda does not return a value";
sema_falloff_nonvoid_lambda_maybe = Warning [ReturnType] (0) "non-void lambda does not return a value in all control paths";
sema_falloff_nonvoid_maybe = Warning [ReturnType] (0) "non-void function does not return a value in all control paths";
sema_falloff_noreturn = Warning [InvalidNoreturn] (0) "function declared 'noreturn' should not return";
sema_fallthrough_invalid_placement = Error (0) "fallthrough annotation does not directly precede switch label";
sema_fallthrough_outside_switch = Error (0) "fallthrough annotation is outside switch statement";
sema_field_designator_non_record = Error (1) "field designator cannot initialize a non-class type {0}";
sema_field_designator_unknown = Error (2) "field designator '{0}' does not refer to any field in type {1}";
sema_field_incomplete = Error (1) "field has incomplete type {0}";
sema_field_instantiates_to_function = Error (1) "data member instantiated with function type {0}";
sema_field_sizeless = Error (1) "field has sizeless type {0}";
sema_field_uninit_use = Warning [Uninitialized] (1) "field {0} is uninitialized when used here";
sema_field_variable_size = Error (0) "fields must have a constant size: 'variable length array in structure' extension will never be supported";
sema_flexible_array_empty_aggregate = Extension [GnuEmptyStruct] (2) "flexible array member '{0}' in otherwise empty {1:struct|class|union} is a GNU extension";
sema_flexible_array_in_array = Extension [FlexibleArrayExtensions] (1) "{0} may not be used as an array element due to flexible array member";
sema_flexible_array_in_struct = Extension [FlexibleArrayExtensions] (1) "'{0}' may not be nested in a struct due to flexible array member";
sema_flexible_array_init = Error (0) "initialization of flexible array member is not allowed";
sema_flexible_array_init_ext = Extension [GnuFlexibleArrayInitializer] (0) "flexible array initialization is a GNU extension";
sema_flexible_array_nontrivial_dtor = Error (2) "flexible array member '{0}' of type {1} with non-trivial destruction";
sema_flexible_array_not_at_end = Error (3) "flexible array member '{0}' with type {1} is not at the end of {2:struct|class|union}";
sema_flexible_array_union = Extension [GnuFlexibleArrayUnionMember] (1) "flexible array member '{0}' in a union is a GNU extension";
sema_flexible_array_virtual_base = Error (2) "flexible array member '{0}' not allowed in {1:struct|class|union} which has a virtual base class";
sema_float_literal_overflow = Warning [LiteralRange] (2) "magnitude of floating-point constant too large for type {0}; maximum is {1}";
sema_float_literal_underflow = Warning [LiteralRange] (2) "magnitude of floating-point constant too small for type {0}; minimum is {1}";
sema_fmv_hidden_member = Error (1) "non-default 'target_version' version of a {0:member|friend} function is not allowed: without the 'fmv' target feature the version is hidden, which a {0:member|friend} function cannot be";
sema_fn_names_verify_failed = Error (2) "function-name record of '{0}' fails its self-check: {1}";
sema_fn_template_spec_ambiguous = Error (1) "function template specialization '{0}' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template";
sema_fn_template_spec_no_match = Error (1) "no function template matches function template specialization '{0}'";
// WP-1551: C++ (GCC accepts it silently; clang rejects it): a plain
// function pointer converted to one whose function type adds GNU
// `noreturn`. In C clang's `-Wincompatible-function-pointer-types` applies.
sema_fnptr_adds_noreturn = Warning [IncompatibleFunctionPointerTypes] (2) "conversion from {0} to {1} adds 'noreturn' to the function type (a GCC extension)";
sema_fold_constraint_mixed_packs = Error (0) "fold expression in a constraint contains a concept template parameter pack and a template parameter pack of another kind";
sema_fold_empty = Error (1) "unary fold expression has empty expansion for operator '{0}' with no fallback value";
sema_fold_packs_both_sides = Error (0) "binary fold expression has unexpanded parameter packs in both operands";
sema_for_range_decl_must_be_var = Error (0) "for range declaration must declare a variable";
sema_for_range_deduction_failure = Error (1) "cannot use type {0} as a range";
sema_for_range_dereference = Error (1) "invalid range expression of type {0}; did you mean to dereference it with '*'?";
sema_for_range_incomplete_type = Error (1) "cannot use incomplete type {0} as a range";
sema_for_range_invalid = Error (2) "invalid range expression of type {0}; no viable {1:'begin'|'end'} function available";
sema_for_range_iter_deduction_failure = Error (1) "cannot use type {0} as an iterator";
sema_for_range_storage_class = Error (2) "loop variable '{0}' may not be declared {1:'extern'|'static'|'__private_extern__'|'auto'|'register'|'constexpr'|'thread_local'}";
sema_format_attribute_implicit_this = Error (0) "format attribute cannot specify the implicit this argument as the format string";
sema_format_attribute_not_string = Error (0) "format argument not a string type";
sema_format_attribute_result_not_string = Error (0) "function does not return string type";
sema_format_conversion_type = Warning [Format] (3) "format specifies type {0} but the argument has {1:type|underlying type} {2}";
sema_format_extra_args = Warning [FormatExtraArgs] (0) "data argument not used by format string";
sema_format_incomplete_specifier = Warning [Format] (0) "incomplete format specifier";
sema_format_insufficient_args = Warning [FormatInsufficientArgs] (0) "more '%' conversions than data arguments";
sema_format_invalid_specifier = Warning [FormatInvalidSpecifier] (1) "invalid conversion specifier '{0}'";
sema_format_nonliteral_noargs = Warning [FormatSecurity] (0) "format string is not a string literal (potentially insecure)";
sema_format_star_type = Warning [Format] (3) "field {0:width|precision} should have type {1}, but argument has type {2}";
sema_format_strftime_third_param = Error (0) "strftime format attribute requires 3rd parameter to be 0";
sema_forward_ref_enum = Error (0) "ISO C++ forbids forward references to 'enum' types";
// clang `ext_forward_ref_enum` (C; WP-1286).
sema_found_in_dependent_base = Error (1) "explicit qualification required to use member '{0}' from dependent base class";
sema_found_later_in_class = Error (1) "member '{0}' used before its declaration";
sema_fp_conversion_rank = ExtWarn [FloatConversionRank] (3) "ISO C++ does not allow converting to {0} from {1} with {2:greater|unordered} conversion rank";
sema_frame_address = WarningOff [FrameAddress] (1) "calling '{0}' with a nonzero argument is unsafe";
sema_friend_decl_with_def_arg_must_be_def = Error (0) "friend declaration specifying a default argument must be a definition";
sema_friend_decl_with_def_arg_redeclared = Error (0) "friend declaration specifying a default argument must be the only declaration";
// clang `err_friend_decl_with_enclosing_temp_constraint_must_be_def` ([temp.friend]/9, WP-1164)
sema_friend_decl_with_enclosing_temp_constraint_must_be_def = Error (0) "friend declaration with a constraint that depends on an enclosing template parameter must be a definition";
sema_friend_def_in_local_class = Error (0) "friend function cannot be defined in a local class";
sema_friend_def_no_match = Error (2) "friend declaration of '{0}' does not match any declaration in {1}";
sema_friend_enum = Warning [FriendEnum] (0) "elaborated enum specifier cannot be declared as a friend";
// [class.friend]/6 (clang `err_friend_function_spec_definition`).
sema_friend_function_spec_def = Error (0) "friend function specialization cannot be defined";
sema_friend_invalid_in_context = Error (0) "'friend' used outside of class";
sema_friend_not_class_or_fn = Error (0) "friends can only be classes or functions";
sema_friend_not_first = Error (0) "'friend' must appear first in a non-function declaration";
// clang `err_non_temp_spec_requires_clause` ([temp.friend]/9, WP-5928).
sema_friend_spec_requires_clause = Error (0) "friend specialization cannot have a trailing requires clause unless it declares a function template";
sema_friend_special_unqualified = Error (1) "must use a qualified name when declaring a {0:constructor|destructor|conversion operator} as a friend";
sema_func_def_incomplete_result = Error (1) "incomplete result type {0} in function definition";
sema_func_returning_array_function = Error (2) "function cannot return {0:array|function} type {1}";
sema_function_attribute_ignored_in_stmt = Warning [IgnoredAttributes] (1) "attribute is ignored on this statement as it only applies to functions; use '{0}' on statements";
// clang `err_function_attribute_mismatch` (WP-808)
sema_function_attribute_mismatch = Error (1) "function declared with '{0}' attribute was previously declared without the '{0}' attribute";
sema_function_partial_spec = Error (0) "function template partial specialization is not allowed";
sema_function_spec_not_in_enclosing_ns = Error (2) "function template specialization of '{0}' not in a namespace enclosing '{1}'";
sema_gcc_requires_variadic = Warning [GccCompat] (1) "GCC requires a function with the {0} attribute to be variadic";
sema_generic_sel_multi_match = Error (2) "controlling expression type {0} compatible with {1} generic association types";
sema_generic_sel_no_match = Error (1) "controlling expression type {0} not compatible with any generic association type";
sema_gnu_array_range = Extension [GnuDesignator] (0) "use of GNU array range extension";
// clang `warn_gnu_inline_cplusplus_without_extern` (WP-585).
sema_gnu_inline_cpp_without_extern = Warning [GnuInlineCppWithoutExtern] (0) "'gnu_inline' attribute without 'extern' in C++ treated as externally available, this changed in Clang 10";
// clang `warn_gnu_inline_attribute_requires_inline` (WP-585).
sema_gnu_inline_requires_inline = Warning [IgnoredAttributes] (0) "'gnu_inline' attribute requires function to be marked 'inline', attribute ignored";
sema_goto_into_protected_scope = Error (0) "cannot jump from this goto statement to its label";
sema_hidden_overloaded_virtual = WarningOff [OverloadedVirtual] (2) "'{0}' hides overloaded virtual {1:function|functions}";
sema_hidden_tag = Error (1) "a type named '{0}' is hidden by a declaration in a different namespace";
sema_ice_ambiguous_conversion = Error (1) "ambiguous conversion from type {0} to an integral or unscoped enumeration type";
sema_ice_explicit_conversion = Error (2) "integral constant expression requires explicit conversion from {0} to {1}";
sema_ice_incomplete_type = Error (1) "integral constant expression has incomplete class type {0}";
sema_ice_not_integral = Error (1) "integral constant expression must have integral or unscoped enumeration type, not {0}";
// clang `err_ice_not_integral` in C (WP-1286).
sema_ice_not_integral_c = Error (1) "integer constant expression must have integer type, not {0}";
sema_ice_too_large_signed = Error (2) "integer constant expression evaluates to value {0} that cannot be represented in a {1}-bit signed integer type";
sema_ice_too_large_unsigned = Error (2) "integer constant expression evaluates to value {0} that cannot be represented in a {1}-bit unsigned integer type";
sema_illegal_initializer = Error (0) "illegal initializer (only variables can be initialized)";
sema_illegal_initializer_type = Error (1) "illegal initializer type {0}";
sema_illegal_storage_class_on_function = Error (0) "illegal storage class on function";
sema_illegal_storage_class_on_var = Error (0) "illegal storage class on file-scoped variable";
sema_illegal_union_or_anon_struct_member = Error (3) "{0:anonymous struct|union} member '{1}' has a non-trivial {2:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor}";
sema_imaginary_constant = Extension [GnuImaginaryConstant] (0) "imaginary constants are a GNU extension";
sema_imaginary_not_supported = Error (0) "imaginary types are not supported";
sema_immediate_address = Error (2) "cannot take address of {0:immediate|consteval} function '{1}' outside of an immediate invocation";
sema_immediate_call_non_constant = Error (2) "call to {0:immediate|consteval} function '{1}' is not a constant expression";
sema_immediate_fn_used_before_defined = Error (1) "immediate function '{0}' used before it is defined";
sema_impcast_bool_to_null_pointer = Warning [BoolConversion] (1) "initialization of pointer of type {0} to null from a constant boolean expression";
sema_impcast_integer_float_precision = WarningOff [ImplicitIntFloatConversion] (2) "implicit conversion from {0} to {1} may lose precision";
sema_impcast_integer_float_precision_constant = Warning [ImplicitConstIntFloatConversion] (4) "implicit conversion from {2} to {3} changes value from {0} to {1}";
sema_impcast_lambda_pointer_to_bool = Warning [PointerBoolConversion] (0) "address of lambda function pointer conversion operator will always evaluate to 'true'";
sema_impcast_pointer_to_bool = Warning [PointerBoolConversion] (2) "address of {0:'{1}'|function '{1}'|array '{1}'} will always evaluate to 'true'";
sema_implicit_coroutine_std_nothrow_type_not_found = Error (0) "std::nothrow was not found; include <new> before defining a coroutine which uses get_return_object_on_allocation_failure()";
sema_implicit_empty_initializer = Error (0) "initializer for aggregate with no elements requires explicit braces";
sema_implicit_exception_spec_mismatch = ExtWarn [ImplicitExceptionSpecMismatch] (1) "function previously declared with an {0:explicit|implicit} exception specification redeclared with an {0:implicit|explicit} exception specification";
sema_implicit_fallthrough = WarningOff [ImplicitFallthrough] (0) "unannotated fall-through between switch labels";
sema_implicit_lib_function_decl = ExtWarn [ImplicitFunctionDeclaration] (2) "implicitly declaring library function '{0}' with type {1}";
sema_implicit_lib_function_decl_c99 = WarningError [ImplicitFunctionDeclaration] (2) "call to undeclared library function '{0}' with type {1}; ISO C99 and later do not support implicit function declarations";
sema_implied_coroutine_type_not_found = Error (1) "{0} type was not found; include <coroutine> before defining a coroutine";
sema_implied_std_coroutine_traits_promise_type_not_class = Error (1) "this function cannot be a coroutine: {0} is not a class";
sema_implied_std_coroutine_traits_promise_type_not_found = Error (1) "this function cannot be a coroutine: {0} has no member named 'promise_type'";
sema_inaccessible_base = Warning [InaccessibleBase] (2) "direct base {0} is inaccessible due to ambiguity:{1}";
sema_incdec_enum = Error (2) "cannot {0:increment|decrement} expression of enum type {1}";
sema_incdec_invalid = Error (2) "cannot {0:increment|decrement} value of type {1}";
sema_incompatible_cond_operands = Error (2) "incompatible operand types ({0} and {1})";
sema_incompatible_exception_specs = Error (0) "target exception specification is not superset of source";
sema_incompatible_library_redecl = Warning [IncompatibleLibraryRedeclaration] (1) "incompatible redeclaration of library function '{0}'";
sema_incomplete_in_exception_spec = Error (2) "{0:|pointer to |reference to }incomplete type {1} is not allowed in exception specification";
sema_incomplete_nested_name_spec = Error (1) "incomplete type {0} named in nested name specifier";
sema_incomplete_type_required = Error (1) "incomplete type {0} where a complete type is required";
sema_incomplete_type_trait = Error (1) "incomplete type {0} used in type trait expression";
sema_inconsistent_deduction = Error (2) "conflicting deduction {0} against {1} for parameter";
sema_inconsistent_missing_override = Warning [InconsistentMissingOverride] (1) "'{0}' overrides a member function but is not marked 'override'";
sema_increment_bool = WarningError [IncrementBool] (0) "ISO C++17 does not allow incrementing expression of type bool";
sema_increment_complex = Extension [C2yExtensions] (1) "'{0}' on an object of complex type is a C2y extension";
sema_indeterminate_param_not_first_decl = Error (1) "'[[indeterminate]]' attribute on parameter {0} must appear on the first declaration of the function";
sema_indirect_goto_in_protected_scope = Error (1) "cannot jump from this {0:indirect|asm} goto statement to one of its possible targets";
sema_indirect_goto_without_addrlabel = Error (0) "indirect goto in function with no address-of-label expressions";
sema_indirection_incomplete = Error (1) "indirection not permitted on operand of type {0}";
sema_indirection_requires_pointer = Error (1) "indirection requires pointer operand ({0} invalid)";
sema_indirection_through_null = Warning [NullDereference] (0) "indirection of non-volatile null pointer will be deleted, not trap";
sema_infinite_recursion = WarningOff [InfiniteRecursion] (0) "all paths through this function will call itself";
sema_init_base_direct_and_virtual = Error (1) "base class initializer {0} names both a direct base class and an inherited virtual base class";
sema_init_capture_deduction_failure = Error (2) "cannot deduce type for lambda capture '{0}' from initializer of type {1}";
sema_init_capture_deduction_failure_from_init_list = Error (1) "cannot deduce type for lambda capture '{0}' from initializer list";
sema_init_capture_multiple_expressions = Error (1) "initializer for lambda capture '{0}' contains multiple expressions";
sema_init_capture_no_expression = Error (1) "initializer missing for lambda capture '{0}'";
sema_init_capture_paren_braces = Error (2) "cannot deduce type for lambda capture '{0}' from {1:parenthesized|nested} initializer list";
sema_init_conversion_failed = Error (5) "cannot initialize {0:a variable|a parameter|return object|a value|a new value|a member subobject|an array element|a base class|an exception object|a lambda capture} of type {1} with an {2:rvalue|lvalue} of type {3}{4}";
sema_init_delegating_alone = Error (0) "an initializer for a delegating constructor must appear alone";
sema_init_element_not_constant = Error (0) "initializer element is not a compile-time constant";
sema_init_for_function_type = Error (1) "cannot create object of function type {0}";
sema_init_incomplete_type = Error (1) "initialization of incomplete type {0}";
sema_init_list_bad_dest = Error (1) "initializer list cannot be used on the left hand side of operator '{0}'";
sema_init_list_constant_narrowing = WarningError [Cxx11Narrowing] (2) "constant expression evaluates to {0} which cannot be narrowed to type {1}";
sema_init_list_constant_narrowing_const_reference = WarningError [Cxx11NarrowingConstReference] (2) "constant expression evaluates to {0} which cannot be narrowed to type {1}";
sema_init_list_type_narrowing = WarningError [Cxx11Narrowing] (2) "type {0} cannot be narrowed to {1} in initializer list";
sema_init_list_type_narrowing_const_reference = WarningError [Cxx11NarrowingConstReference] (2) "type {0} cannot be narrowed to {1} in initializer list";
sema_init_list_variable_narrowing = WarningError [Cxx11Narrowing] (2) "non-constant-expression cannot be narrowed from type {0} to {1} in initializer list";
sema_init_list_variable_narrowing_const_reference = WarningError [Cxx11NarrowingConstReference] (2) "non-constant-expression cannot be narrowed from type {0} to {1} in initializer list";
sema_init_list_variadic = Error (1) "cannot pass initializer list to variadic {0:function|block|method|constructor}";
sema_init_mem_not_member_or_base = Error (1) "member initializer '{0}' does not name a non-static data member or base class";
sema_init_missing_default_ctor = Error (4) "{0:constructor for|implicit default constructor for} {1} must explicitly initialize the {2:base class|member} {3} which does not have a default constructor";
sema_init_multiple_base = Error (1) "multiple initializations given for base {0}";
sema_init_multiple_member = Error (1) "multiple initializations given for non-static member {0}";
sema_init_multiple_union = Error (0) "initializing multiple members of union";
sema_init_not_base = Error (2) "type {0} is not a direct or virtual base of {1}";
sema_init_not_class = Error (1) "constructor initializer {0} does not name a class";
sema_init_priority_object_attr = Error (0) "can only use 'init_priority' attribute on file-scope definitions of objects of class type";
sema_init_priority_reserved = WarningError [InitPriorityReserved] (1) "requested 'init_priority' {0} is reserved for internal use";
sema_init_reference_member_uninitialized = Error (1) "reference member of type {0} uninitialized";
sema_init_string_too_long = Error (2) "initializer-string for char array is too long, array size is {0} but initializer has size {1} (including the null terminating character)";
// clang `ext_initializer_string_for_char_array_too_long` in C (WP-1286).
sema_init_string_too_long_c = ExtWarn [ExcessInitializers] (0) "initializer-string for char array is too long";
sema_init_uninit_member = Error (4) "{0:constructor for|implicit default constructor for} {1} must explicitly initialize the {2:reference|const} member {3}";
sema_init_vector_element_failed = Error (3) "cannot initialize a vector element of type {0} with an {1:rvalue|lvalue} of type {2}";
sema_initializer_overrides = ExtWarn [InitializerOverrides] (1) "initializer {0:partially |}overrides prior initialization of this subobject";
sema_initializer_overrides_destructed = Error (1) "initializer would partially override prior initialization of object of type {0} with non-trivial destruction";
sema_initializer_union_overrides = WarningError [InitializerOverrides] (1) "initializer {0:partially |}overrides prior initialization of this subobject";
sema_inline_decl_follows_def = Error (1) "inline declaration of '{0}' follows non-inline definition";
sema_inline_declaration_block_scope = Error (1) "inline declaration of '{0}' not allowed in block scope";
sema_inline_main = Error (0) "'main' is not allowed to be declared inline";
sema_inline_namespace_mismatch = Error (0) "non-inline namespace cannot be reopened as inline";
sema_inline_namespace_reopened_noninline = Warning [InlineNamespaceReopenedNoninline] (0) "inline namespace reopened as a non-inline namespace";
sema_inline_non_function = Error (1) "'inline' can only appear on functions{0:| and non-local variables}";
// A pattern member that failed to instantiate with no error reported
// (WP-1054; spec/sema-templates.md §4.6): an internal error, never a
// silent drop.
sema_inst_member_dropped = Error (2) "kiln: internal error: member '{0}' of {1} was not instantiated and no diagnostic says why";
// A statement of an instantiated function body, or a complete-class
// context part of a local class member, that failed to instantiate with
// no error reported (WP-905; spec/sema-templates.md §4.6).
sema_inst_part_dropped = Error (2) "kiln: internal error: {0} in {1} was not instantiated and no diagnostic says why";
sema_int_literal_implicitly_unsigned = ExtWarn [ImplicitlyUnsignedLiteral] (0) "integer literal is too large to be represented in a signed integer type, interpreting as unsigned";
sema_int_literal_too_large = Error (0) "integer literal is too large to be represented in any integer type";
// WP-1331: a `wb` literal wider than `BITINT_MAXWIDTH` with its sign bit
// (clang `err_integer_literal_too_large` with `signed `).
sema_int_literal_too_large_signed = Error (0) "integer literal is too large to be represented in any signed integer type";
sema_integer_complex = Extension [GnuComplexInteger] (0) "complex integer types are a GNU extension";
sema_integer_constant_overflow = Warning [IntegerOverflow] (2) "overflow in expression; result is {0} with type {1}";
sema_integer_constants_in_conditional_always_true = Warning [TautologicalConstantCompare] (0) "converting the result of '?:' with integer constants to a boolean always evaluates to 'true'";
sema_integer_pack_outside_template = Error (0) "use of built-in parameter pack '__integer_pack' outside of a template";
sema_integer_seq_integral_element_type = Error (0) "integer sequences must have integral element type";
sema_integer_seq_negative_length = Error (0) "integer sequences must have non-negative sequence length";
sema_integer_seq_too_long = Error (2) "integer sequence length {0} exceeds the implementation limit of {1}";
sema_internal_in_extern_inline = ExtWarn [StaticInInline] (2) "using static {0:function|variable} {1} in an inline function with external linkage is a C2y extension";
sema_internal_in_extern_inline_19 = ExtWarn [StaticInInline] (2) "static {0:function|variable} {1} is used in an inline function with external linkage";
sema_internal_in_extern_inline_quiet = Extension [StaticInInline] (2) "using static {0:function|variable} {1} in an inline function with external linkage is a C2y extension";
sema_internal_in_extern_inline_quiet_19 = Extension [StaticInInline] (2) "static {0:function|variable} {1} is used in an inline function with external linkage";
sema_internal_linkage_local_storage = Warning [IgnoredAttributes] (0) "'internal_linkage' attribute on a non-static local variable is ignored";
sema_invalid_asm_value_for_constraint = Error (2) "value '{0}' out of range for constraint '{1}'";
sema_invalid_branch_protection_spec = Error (1) "invalid or misplaced branch protection specification '{0}'";
sema_invalid_complex_spec = Error (1) "'_Complex {0}' is invalid";
sema_invalid_cpu_specific_dispatch_value = Error (2) "invalid option '{0}' for {1}";
sema_invalid_decl_spec_in_nontype_parm = Error (0) "invalid declaration specifier in template non-type parameter";
sema_invalid_declarator_global_scope = Error (1) "definition or redeclaration of '{0}' cannot name the global scope";
sema_invalid_declarator_in_function = Error (1) "definition or redeclaration of '{0}' not allowed inside a function";
sema_invalid_declarator_scope = Error (3) "cannot define or redeclare '{0}' here because namespace '{1}' does not enclose namespace '{2}'";
sema_invalid_float_suffix = Error (1) "invalid suffix '{0}' on floating constant";
sema_invalid_incomplete_type_use = Error (1) "invalid use of incomplete type {0}";
sema_invalid_member_in_static = Error (2) "invalid use of member '{0}' in {1:static|explicit object} member function";
sema_invalid_nonstatic_member_use = Error (1) "invalid use of non-static data member '{0}'";
sema_invalid_operands = Error (2) "invalid operands to binary expression ({0} and {1})";
sema_invalid_pcs = Error (0) "invalid PCS type";
sema_invalid_storage_class_in_func_decl = Error (0) "invalid storage class specifier in function declarator";
sema_invalid_unary_operand = Error (1) "invalid argument type {0} to unary expression";
sema_invalid_use_of_function_type = Error (0) "a function type is not allowed here";
sema_keyword_attr_not_type_attr = Error (1) "{0} cannot be applied to types";
sema_keyword_attr_on_decl = Error (1) "{0} cannot be applied to a declaration";
sema_keyword_attrs_not_compatible = Error (2) "{0} and {1} are not compatible";
// WP-1426: the AArch64 SME keyword attributes (clang SemaType
// `handleArmStateAttribute`, SemaDecl `ActOnFunctionDeclarator`,
// SemaChecking `checkCall`, SemaDeclCXX `CheckOverridingFunctionAttributes`).
sema_keyword_not_supported_on_target = Error (1) "{0} is not supported on this target";
sema_keyword_wrong_decl_type = Error (2) "{0} only applies to {1}";
sema_lambda_capture_anonymous_var = Error (0) "unnamed variable cannot be implicitly captured in a lambda expression";
sema_lambda_capture_default_arg = Error (0) "lambda expression in default argument cannot capture any entity";
sema_lambda_capture_default_non_local = Error (0) "non-local lambda expression cannot have a capture-default";
sema_lambda_impcap = Error (1) "variable '{0}' cannot be implicitly captured in a lambda with no capture-default specified";
sema_lambda_in_constant_expression = Error (0) "a lambda expression may not appear inside of a constant expression";
// C++17 [expr.prim.lambda]/2 (clang `err_lambda_in_invalid_context`): a
// lambda-expression in a template-argument, before C++20.
sema_lambda_in_invalid_context = Error (0) "a lambda expression cannot appear in this context";
// C++11-17 [expr.prim.lambda]/2 (clang `err_lambda_unevaluated_operand`).
sema_lambda_unevaluated_operand = Error (0) "lambda expression in an unevaluated operand";
sema_language_linkage_spec_unknown = Error (0) "unknown linkage language";
sema_late_asm_label = Error (1) "cannot apply asm label to {0:variable|function} after its first use";
sema_left_shift_always = Warning [TautologicalConstantCompare] (1) "converting the result of '<<' to a boolean always evaluates to {0:false|true}";
// -fclang-compat=22; clang 19 prints the operand (`_expr`, not a `_19`
// row: the argument counts differ).
sema_left_shift_in_bool_context = WarningOff [IntInBoolContext] (0) "converting the result of '<<' to a boolean; did you mean to compare with '0'?";
// clang 19 wording of `sema_left_shift_in_bool_context`.
sema_left_shift_in_bool_context_expr = WarningOff [IntInBoolContext] (1) "converting the result of '<<' to a boolean; did you mean '({0}) != 0'?";
sema_lifetimebound_ctor_dtor = Error (1) "'lifetimebound' attribute cannot be applied to a {0:constructor|destructor}";
sema_lifetimebound_no_object_param = Error (1) "'lifetimebound' attribute cannot be applied; {0:static |non-}member function has no implicit object parameter";
sema_likelihood_if_conflict = Warning [IgnoredAttributes] (1) "conflicting attributes '{0}' are ignored";
sema_list_init_in_parens = Error (2) "cannot initialize {0:non-class|reference} type {1} with a parenthesized initializer list";
sema_literal_conversion = Warning [LiteralConversion] (4) "implicit conversion from {0} to {1} changes value from {2} to {3}";
sema_literal_conversion_out_of_range = Warning [LiteralConversion] (2) "implicit conversion of out of range value from {0} to {1} is undefined";
sema_literal_operator_bad_param_count = Error (0) "non-template literal operator must have one or two parameters";
sema_literal_operator_default_argument = Error (0) "literal operator cannot have a default argument";
sema_literal_operator_extern_c = Error (0) "literal operator must have C++ linkage";
sema_literal_operator_id_outside_namespace = Error (1) "non-namespace scope '{0}' cannot have a literal operator member";
sema_literal_operator_invalid_param = Error (0) "parameter of literal operator must have type 'unsigned long long', 'long double', 'char', 'wchar_t', 'char16_t', 'char32_t', or 'const char *'";
sema_literal_operator_outside_namespace = Error (1) "literal operator {0} must be in a namespace or global scope";
sema_literal_operator_param = Error (2) "invalid literal operator parameter type {0}, did you mean {1}?";
sema_literal_operator_template = Error (0) "template parameter list for literal operator must be either 'char...' or 'typename T, T...'";
sema_literal_operator_template_with_params = Error (0) "literal operator template cannot have any parameters";
sema_loader_uninitialized_extern = Error (1) "variable {0} cannot be declared both 'extern' and with the 'loader_uninitialized' attribute";
sema_loader_uninitialized_init = Error (0) "variable with 'loader_uninitialized' attribute cannot have an initializer";
sema_loader_uninitialized_trivial_ctor = Error (0) "variable with 'loader_uninitialized' attribute must have a trivial default constructor";
sema_loop_attr_conflict = Error (1) "conflicting loop attribute {0}";
sema_lvalue_cast_not_supported = Error (0) "assignment to cast is illegal, lvalue casts are not supported";
sema_lvalue_ref_bind_to_initlist = Error (2) "{0:non-const|volatile} lvalue reference to type {1} cannot bind to an initializer list temporary";
sema_lvalue_ref_bind_to_temporary = Error (3) "{0:non-const|volatile} lvalue reference to type {1} cannot bind to a temporary of type {2}";
sema_lvalue_ref_bind_to_unrelated = Error (3) "{0:non-const|volatile} lvalue reference to type {1} cannot bind to a value of unrelated type {2}";
sema_machine_mode = Error (2) "{0:unknown|unsupported} machine mode {1}";
sema_main_arg_wrong = Error (3) "{0:first|second|third} parameter of 'main' ({1:argument count|argument array|environment}) must be of type {2}";
sema_main_attached_to_named_module = Warning [MainAttachedToNamedModule] (0) "'main' never has module linkage";
sema_main_c_linkage_variable = Error (0) "main cannot be declared as a variable with C language linkage";
sema_main_extern_c = ExtWarn [Main] (0) "'main' should not be 'extern \"C\"'";
sema_main_global_variable = Error (0) "main cannot be declared as a variable in the global scope";
sema_main_global_variable_19 = Error (0) "main cannot be declared as global variable";
sema_main_one_arg = Warning [Main] (0) "only one parameter on 'main' declaration";
sema_main_returns_bool_literal = Warning [Main] (0) "bool literal returned from 'main'";
sema_main_returns_nonint = Error (0) "'main' must return 'int'";
// clang `ext_main_returns_nonint` (GNU C; WP-1286).
sema_main_returns_nonint_gnu_c = Warning [MainReturnType] (0) "return type of 'main' is not 'int'";
sema_main_surplus_args = Error (1) "too many parameters ({0}) for 'main': must be 0, 2, or 3";
sema_main_template = Error (0) "'main' cannot be a template";
sema_main_used = Extension [Main] (0) "referring to 'main' within an expression is a Clang extension";
sema_main_variadic = ExtWarn [Main] (0) "'main' is not allowed to be declared variadic";
sema_make_signed_bad_type = Error (2) "'{0:make_signed|make_unsigned}' is only compatible with non-bool integers and enum types, but was given {1}";
sema_malformed_std_class_template = Error (1) "std::{0} must be a class template with a single type parameter";
sema_malformed_std_coroutine_handle = Error (0) "std::coroutine_handle isn't a class template";
sema_malformed_std_coroutine_traits = Error (0) "std::coroutine_traits isn't a class template";
sema_malloc_deallocator_not_function = Error (0) "'malloc' argument for deallocator is not a function";
sema_malloc_deallocator_not_named_function = Error (1) "'malloc' argument '{0}' is not a function";
sema_malloc_deallocator_not_pointer = Error (3) "'malloc' argument '{0}' refers to non-pointer type {1} of '{2}'";
sema_malloc_deallocator_requires_pointer = Error (1) "'malloc' argument '{0}' must take a pointer type as its first argument";
sema_many_braces_around_scalar = ExtWarn [ManyBracesAroundScalarInit] (0) "too many braces around scalar initializer";
// kiln-only (WP-6441, spec/sema-templates.md §8.5): the same warning for
// braces a pattern kept, formed again; not a substitution failure.
sema_many_braces_around_scalar_kept = ExtWarn [ManyBracesAroundScalarInit] (0) "too many braces around scalar initializer";
sema_matrix_types_disabled = Error (0) "matrix types extension is disabled. Pass -fenable-matrix to enable it";
sema_maybe_uninit_var = WarningOff [ConditionalUninitialized] (2) "variable {0} may be uninitialized when {1:used here|captured by block}";
sema_member_call_without_object = Error (0) "call to non-static member function without an object argument";
sema_member_decl_no_match = Error (2) "out-of-line declaration of '{0}' does not match any declaration in {1}";
sema_member_def_no_match = Error (2) "out-of-line definition of '{0}' does not match any declaration in {1}";
sema_member_def_ret_type_mismatch = Error (1) "return type of out-of-line definition of '{0}' differs from that in the declaration";
// WP-3274: clang err_member_def_undefined_record.
sema_member_def_undefined_record = Error (2) "out-of-line definition of '{0}' from class {1} without definition";
sema_member_extra_qualification = Error (1) "extra qualification on member '{0}'";
sema_member_fn_drops_quals = Error (3) "'this' argument to member function '{0}' has type {1}, but function is not marked {2}";
sema_member_fn_object_address_space = Error (2) "cannot initialize object parameter of type {0} with an expression of type {1}";
sema_member_fn_ref_qual_mismatch = Error (3) "'this' argument to member function '{0}' is an {1:lvalue|rvalue}, but function has {2:non-const lvalue|rvalue} ref-qualifier";
sema_member_name_of_class = Error (1) "member '{0}' has the same name as its class";
sema_member_not_yet_instantiated = Error (2) "no member '{0}' in {1}; it has not yet been instantiated";
sema_member_pointer_conv_via_virtual = Error (3) "conversion from pointer to member of class {0} to pointer to member of class {1} via virtual base {2} is not allowed";
sema_member_qualification = Error (1) "non-friend class member '{0}' cannot have a qualified name";
sema_member_redeclared = Error (0) "class member cannot be redeclared";
sema_member_redeclared_tag = ExtWarn [RedeclaredClassMember] (0) "class member cannot be redeclared";
sema_member_reference_incomplete = Error (1) "member access into incomplete type {0}";
sema_member_reference_needs_call = Error (0) "base of member reference is a function; perhaps you meant to call it with no arguments?";
sema_member_reference_struct_union = Error (1) "member reference base type {0} is not a structure or union";
sema_member_reference_suggestion = Error (2) "member reference type {0} is {1:a|not a} pointer; did you mean to use '{1:->|.}'?";
sema_member_reference_unknown = Error (3) "cannot refer to member '{0}' in {1} with '{2:.|->}'";
sema_member_template_field = Error (1) "data member {0} cannot be a member template";
sema_member_type_via_access = Error (3) "cannot refer to type member '{0}' in {1} with '{2:.|->}'";
sema_mempointer_in_nonclass_type = Error (1) "member pointer refers into non-class type {0}";
sema_mismatched_visibility = Error (0) "visibility does not match previous declaration";
sema_mismatching_type_aware_cleanup_deallocator = Error (3) "type aware '{0}' requires a matching type aware {1:|placement }'{2}' to be declared in the same scope";
sema_missing_constinit = Warning [MissingConstinit] (1) "'constinit' specifier missing on initializing declaration of '{0}'";
sema_missing_default_arg = Error (1) "missing default argument on parameter '{0}'";
sema_missing_default_arg_unnamed = Error (0) "missing default argument on parameter";
sema_missing_exception_spec = Error (2) "'{0}' is missing exception specification '{1}'";
sema_missing_exception_spec_ext = ExtWarn [MissingExceptionSpec] (2) "'{0}' is missing exception specification '{1}'";
sema_missing_noreturn = WarningOff [MissingNoreturn] (1) "function '{0}' could be declared with attribute 'noreturn'";
sema_mode_complex_vector_base = Error (0) "type of machine mode does not support base vector types";
sema_mode_enum_vector = Error (1) "mode {0} is not supported for enumeration types";
sema_mode_not_primitive = Error (0) "mode attribute only supported for integer and floating-point types";
sema_mode_wrong_type = Error (0) "type of machine mode does not match type of base type";
sema_modifying_shadowing_decl = WarningOff [ShadowFieldInConstructorModified] (2) "modifying constructor parameter {0} that shadows a field of {1}";
sema_module_decl_not_first = Error (0) "module declaration must occur at the start of the translation unit";
sema_module_export_anon_ns = Error (0) "anonymous namespaces cannot be exported";
sema_module_export_in_anon_ns = Error (0) "export declaration appears within anonymous namespace";
sema_module_export_in_private = Error (0) "export declaration cannot be used in a private module fragment";
sema_module_export_internal = Error (1) "declaration of '{0}' with internal linkage cannot be exported";
sema_module_export_nested = Error (0) "export declaration appears within another export declaration";
sema_module_export_non_namespace_scope_name = Error (1) "cannot export '{0}' as it is not at namespace scope";
sema_module_export_not_interface = Error (0) "export declaration can only be used within a module interface";
sema_module_export_redecl_module_linkage = Error (1) "cannot export redeclaration '{0}' here since the previous declaration has module linkage";
sema_module_export_using_internal = Error (2) "using declaration referring to '{0}' with {1:internal|module} linkage cannot be exported";
// [basic.link]/15, /17: a declaration in a module interface that names a TU-local entity (GCC 16.1 rejects; clang 22 warns -WTU-local-entity-exposure; WP-1678).
sema_module_exposure = Error (2) "declaration of '{0}' exposes TU-local entity '{1}'";
sema_module_gmf_not_first = Error (0) "'module;' introducing a global module fragment can appear only at the start of the translation unit";
sema_module_import_not_file_scope = Error (2) "import of module '{0}' appears within {1}";
sema_module_import_not_first = Error (0) "imports must immediately follow the module declaration";
sema_module_multiple_decls = Error (0) "translation unit contains multiple module declarations";
sema_module_partition_import_outside = Error (0) "module partition imports must be within a module purview";
sema_module_private_in_impl = Error (0) "private module fragment in module implementation unit";
sema_module_private_no_module = Error (0) "private module fragment declaration with no preceding module declaration";
sema_module_private_redefined = Error (0) "private module fragment redefined";
sema_module_redecl_attachment = Error (3) "declaration of '{0}' in {1} follows declaration in {2}";
// [basic.link]/15.1.2: a use in an inline variable's initializer in a module interface (clang 22's -WTU-local-entity-exposure warning, its text; WP-1678).
sema_module_tu_local_exposed = Warning [TULocalEntityExposure] (1) "TU local entity '{0}' is exposed";
sema_module_unimported_use = Error (2) "declaration of '{0}' must be imported from module '{1}' before it is required";
sema_module_unimported_use_header = Error (1) "missing '#include'; '{0}' must be declared before it is used";
sema_module_unimported_use_header_name = Error (2) "missing '#include {1}'; '{0}' must be declared before it is used";
sema_mptr_in_nonclass = Error (1) "'{0}' does not point into a class";
sema_mptr_in_nonclass_22 = Error (0) "member pointer does not point into a class";
sema_mptr_to_reference = Error (2) "'{0}' declared as a member pointer to a reference of type {1}";
sema_mptr_to_void = Error (1) "'{0}' declared as a member pointer to void";
sema_multiple_default_labels = Error (0) "multiple default labels in one switch";
sema_multiple_final_overriders = Error (2) "virtual function '{0}' has more than one final overrider in {1}";
sema_multiversion_after_used = Error (0) "function declaration cannot become a multiversioned function after first usage";
sema_multiversion_diff = Error (1) "multiversioned function declaration has a different {0:calling convention|return type|constexpr specification|inline specification|linkage|language linkage}";
sema_multiversion_disallowed_other_attr = Error (2) "attribute '{0}' multiversioning cannot be combined with attribute '{1}'";
sema_multiversion_doesnt_support = Error (2) "attribute '{0}' multiversioned functions do not yet support {1:function templates|virtual functions|deduced return types|constructors|destructors|deleted functions|defaulted functions|constexpr functions|consteval functions|lambdas}";
sema_multiversion_duplicate = Error (0) "multiversioned function redeclarations require identical target attributes";
sema_multiversion_duplicate_entries = Warning [FunctionMultiversion] (0) "CPU list contains duplicate entries; attribute ignored";
sema_multiversion_not_allowed_on_main = Error (0) "'main' cannot be a multiversioned function";
sema_multiversion_required_in_redecl = Error (1) "function declaration is missing {0:'target'|'cpu_specific' or 'cpu_dispatch'|'target_version'} attribute in a multiversioned function";
sema_multiversion_types_mixed = Error (0) "multiversioning attributes cannot be combined";
sema_musttail_callconv_mismatch = Error (1) "cannot perform a tail call to function{0} because it uses an incompatible calling convention";
sema_musttail_member_mismatch = Error (3) "{0:non-member|static member|non-static member|pointer-to-member} function cannot perform a tail call to {1:non-member|static member|non-static member|pointer-to-member} function{2}";
sema_musttail_mismatch = Error (1) "cannot perform a tail call to function{0} because its signature is incompatible with the calling function";
// clang `[[clang::musttail]]` (WP-809)
sema_musttail_needs_call = Error (1) "'{0}' attribute requires that the return value is the result of a function call";
sema_musttail_needs_trivial_args = Error (0) "tail call requires that the return value, all parameters, and any temporaries created by the expression are trivially destructible";
sema_musttail_no_return = Error (1) "'{0}' attribute may not be used with no-return-attribute functions";
sema_musttail_no_variadic = Error (1) "'{0}' attribute may not be used with variadic functions";
sema_musttail_scope = Error (0) "cannot perform a tail call from this return statement";
sema_musttail_structors_forbidden = Error (2) "cannot perform a tail call {0:from|to} a {1:constructor|destructor}";
sema_mutable_const = Error (0) "'mutable' and 'const' cannot be mixed";
sema_mutable_function = Error (0) "'mutable' cannot be applied to functions";
// [dcl.stc]/9 (WP-327)
sema_mutable_nonmember = Error (0) "'mutable' can only be applied to member variables";
sema_mutable_reference = Error (0) "'mutable' cannot be applied to references";

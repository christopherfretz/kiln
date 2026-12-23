// Diagnostic ids `sema_s*` to `sema_z*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

sema_section_conflict = Error (2) "{0} causes a section type conflict with {1}";
sema_section_mismatch = Warning [Section] (0) "section does not match previous declaration";
sema_selectany_non_extern_data = Error (0) "'selectany' can only be applied to data items with external linkage";
// WP-2072: an evaluation session's run of a constexpr entry that is not an
// immediate function failed (spec/eval-session.md §7); the notes are
// those clang gives for `constexpr R v = f();`.
sema_session_entry_non_constant = Error (1) "call to constexpr function '{0}' is not a constant expression";
sema_shadow_field = WarningOff [ShadowField] (4) "{3:parameter|non-static data member} {0} {3:|of {1} }shadows member inherited from type {2}";
sema_shift_gt_typewidth = Warning [ShiftCountOverflow] (0) "shift count >= width of type";
sema_shift_negative = Warning [ShiftCountNegative] (0) "shift count is negative";
sema_shuffle_mask = Error (2) "mask argument to '__builtin_shuffle' must be a vector of integers with as many elements as {1}, each of the same size ({0} invalid)";
// WP-1548: GCC's `__builtin_shuffle` (GCC "'__builtin_shuffle' arguments
// must be vectors", "... last argument must be an integer vector", "...
// number of elements ... should be the same", "... inner type must have
// the same size as inner type of the mask"), in clang's style.
sema_shuffle_non_vector = Error (1) "{0:first argument|first two arguments} to '__builtin_shuffle' must be {0:a vector|vectors}";
sema_shufflevector_argument_too_large = Error (0) "index for __builtin_shufflevector must be less than the total number of vector elements";
sema_shufflevector_incompatible_vec = Error (1) "first two arguments to '{0}' must have the same type";
sema_shufflevector_non_vector = Error (1) "first two arguments to '{0}' must be vectors";
sema_shufflevector_nonconstant_arg = Error (0) "index for __builtin_shufflevector must be a constant integer";
// [expr.typeid]/3 (WP-219)
sema_side_effects_typeid = Warning [PotentiallyEvaluatedExpression] (0) "expression with side effects will be evaluated despite being used as an operand to 'typeid'";
sema_side_effects_unevaluated_context = Warning [UnevaluatedExpression] (0) "expression with side effects has no effect in an unevaluated context";
sema_single_bit_bitfield_constant_conversion = Warning [SingleBitBitfieldConstantConversion] (3) "implicit truncation from {0} to a one-bit wide bit-field changes value from {1} to {2}";
sema_size_t_literal_too_large = Error (1) "{0:signed |}'size_t' literal is out of range of possible {0:signed |}'size_t' values";
sema_sizeof_array_decay = Warning [SizeofArrayDecay] (2) "sizeof on pointer operation will return size of {0} instead of {1}";
sema_sizeof_array_param = Warning [SizeofArrayArgument] (2) "sizeof on array function parameter will return size of {0} instead of {1}";
sema_sizeof_bitfield = Error (1) "invalid application of '{0}' to bit-field";
sema_sizeof_function = Extension [PointerArith] (1) "invalid application of '{0}' to a function type";
sema_sizeof_function_expr = Error (1) "invalid application of '{0}' to a function type";
sema_sizeof_incomplete = Error (2) "invalid application of '{0}' to an incomplete type {1}";
sema_sizeof_pack_no_pack = Error (1) "{0} does not refer to the name of a parameter pack";
sema_sizeof_sizeless = Error (2) "invalid application of '{0}' to sizeless type {1}";
sema_sizeof_void = Extension [PointerArith] (1) "invalid application of '{0}' to a void type";
sema_sme_attr_mismatch = Error (2) "function declared {0} was previously declared {1}, which has different SME function attributes";
sema_sme_attr_wrong_type = Error (2) "{0} only applies to function types; type here is {1}";
sema_sme_call_no_sme = Error (0) "call to a streaming function requires 'sme'";
sema_sme_definition_sm_no_sme = Error (0) "function executed in streaming-SVE mode requires 'sme'";
sema_sme_definition_za_no_sme = Error (0) "function using ZA state requires 'sme'";
sema_sme_definition_zt0_no_sme2 = Error (0) "function using ZT0 state requires 'sme2'";
sema_sme_unimplemented_za_save_restore = Error (0) "call to a function that shares state other than 'za' from a function that has live 'za' state requires a spill/fill of ZA, which is not yet implemented";
sema_sme_za_call_no_za_state = Error (0) "call to a shared ZA function requires the caller to have ZA state";
sema_sme_zt0_call_no_zt0_state = Error (0) "call to a shared ZT0 function requires the caller to have ZT0 state";
sema_sometimes_uninit_var = WarningOff [SometimesUninitialized] (5) "variable {0} is {1:used|captured} uninitialized whenever {2:'{3}' loop {4}|'{3}' loop {4}|switch {3} is taken|its declaration is reached|{3} is called|'{3}' condition is {4}}";
sema_spaceship_narrowing_const = Error (2) "argument to 'operator<=>' evaluates to {0}, which cannot be narrowed to type {1}";
sema_spaceship_narrowing_var = Error (2) "argument to 'operator<=>' cannot be narrowed from type {0} to {1}";
sema_spec_after_instantiation = Error (1) "explicit specialization of '{0}' after instantiation";
sema_spec_member_not_instantiated = Error (1) "specialization of member '{0}' does not specialize an instantiated member";
sema_spec_redecl_global_scope = Error (2) "{0:class template|class template partial|variable template|variable template partial|function template} specialization of '{1}' must occur at global scope";
// [temp.expl.spec]/3, [temp.spec.partial.general]/4 (WP-1178)
sema_spec_redecl_out_of_class_scope = Error (3) "{0:class template|class template partial|variable template|variable template partial|function template|member function|static data member|member class|member enumeration} specialization of '{1}' not in class '{2}' or an enclosing namespace";
sema_special_redeclared = Error (1) "{0:constructor|destructor|conversion function} cannot be redeclared";
sema_specialization_not_primary_template = Error (2) "cannot reference member of primary template because deduced class template specialization {0} is {1:instantiated from a partial|an explicit} specialization";
sema_specialize_member_of_template = Error (0) "cannot specialize (with 'template<>') a member of an unspecialized template";
// WP-1552: GCC's `__builtin_speculation_safe_value` ("both arguments must
// be compatible"), in clang's style.
sema_speculation_safe_value_mismatch = Error (2) "second argument to '__builtin_speculation_safe_value' must have the type of the first, or both must be pointers ({0} vs {1})";
// [expr.prim.id.qual]/2 (WP-474)
sema_splice_declarative_scope = Error (0) "a splice-scope-specifier cannot be used in a declarative nested-name-specifier";
// [namespace.udir]/1 (WP-474)
sema_splice_dependent_namespace = Error (1) "the splice-specifier of a {0} cannot be dependent";
// [namespace.udir]/1 (WP-474)
sema_splice_global_namespace = Error (1) "the splice-specifier of a {0} cannot designate the global namespace";
// [expr.prim.splice]/2.1.4 (WP-781)
sema_splice_intervening_lambda = Error (1) "cannot splice local entity '{0}' for which there is an intervening lambda expression";
// [basic.def.odr]/10: a splice designating another function's local (WP-1524)
sema_splice_local_other_function = Error (2) "use of local variable '{0}' with automatic storage from {1}";
// [expr.prim.splice]/2.7, [temp.names]/3: a splice designating a
// template needs `template` (WP-1505); GCC 16.1 pedwarns too
sema_splice_missing_template_kw = ExtWarn [MissingTemplateKeyword] (0) "missing 'template' keyword before a splice-specifier that designates a template";
sema_splice_not_constant = Error (0) "splice operand must be a constant expression";
// [expr.prim.splice]/2 (WP-474)
sema_splice_not_expression = Error (0) "splice in an expression position does not designate a variable, function, enumerator, value or object";
// [expr.prim.splice]/3: `template [: r :]` without arguments (WP-1489)
sema_splice_not_function_template = Error (0) "splice after 'template' without a template argument list does not designate a function template";
sema_splice_not_info = Error (1) "splice operand of type {0} is not a reflection";
// [expr.ref]/2 (WP-474)
sema_splice_not_member = Error (1) "splice in a member access position does not designate a member of {0}";
// [namespace.udir]/1 (WP-474)
sema_splice_not_namespace = Error (0) "splice in a namespace position does not designate a namespace";
// [basic.lookup.qual.general]/1 (WP-474)
sema_splice_not_scope = Error (0) "splice in a scope position does not designate a class, namespace or enumeration";
// [temp.names]/1 with a splice-specialization-specifier (WP-482)
sema_splice_not_template = Error (0) "splice before a template argument list does not designate a template";
sema_splice_not_type = Error (0) "splice in a type position does not designate a type";
// [expr.prim.splice]/2: an object reflection no lvalue designates, with
// no earlier error: an invariant of `object_lvalue`, never a silent drop
// (WP-1743; spec/reflection.md §5)
sema_splice_object_no_expression = Error (1) "kiln: internal error: no expression designates the object of type {0} the splice's reflection represents";
// [expr.prim.splice]/2 (WP-474)
sema_splice_special_member = Error (1) "a splice-expression cannot designate a {0:constructor|destructor}";
// [expr.prim.splice]/2.1 (WP-1524)
sema_splice_unnamed_bit_field = Error (0) "a splice-expression cannot designate an unnamed bit-field";
// [expr.prim.splice]/2: a value reflection no prvalue spells, with no
// earlier error: an invariant of `nttp_arg_expr`, never a silent drop
// (WP-1743; spec/reflection.md §5)
sema_splice_value_no_expression = Error (1) "kiln: internal error: no expression stands for the value of type {0} the splice's reflection represents";
sema_stack_exhausted = Fatal (1) "kiln: stack exhausted during {0:parsing|template instantiation|constant evaluation}; reduce nesting or raise -fkiln-stack-size";
sema_standalone_specifier = ExtWarn [MissingDeclarations] (1) "'{0}' is not permitted on a declaration of a type";
sema_standalone_tag_qualifier = Error (1) "forward declaration of {0:class|struct|union|enum} cannot have a nested name specifier";
sema_statement_requires_integer = Error (1) "statement requires expression of integer type ({0} invalid)";
sema_static_array_too_small = Warning [ArrayBounds] (3) "array argument is too small; {2:contains {0} elements|is of size {0}}, callee requires at least {1}";
sema_static_assert_failed = Error (0) "static assertion failed";
sema_static_assert_failed_msg = Error (1) "static assertion failed: {0}";
sema_static_assert_invalid_mem_fn_ret_ty = Error (2) "the message in a static assertion must have a '{0:size|data}()' member function returning an object convertible to '{1}'";
sema_static_assert_invalid_message = Error (0) "the message in a static assertion must be a string literal or an object with 'data()' and 'size()' member functions";
sema_static_assert_message_constexpr = Error (0) "the message in a static assertion must be produced by a constant expression";
sema_static_assert_message_not_constant = WarningOff [InvalidStaticAssertMessage] (0) "the message in this static assertion is not a constant expression";
sema_static_assert_missing_member_function = Error (1) "the message object in this static assertion is missing {0:a 'size()' member function|a 'data()' member function|'data()' and 'size()' member functions}";
sema_static_assert_not_ice = Error (0) "static assertion expression is not an integral constant expression";
sema_static_assert_requirement_failed = Error (1) "static assertion failed due to requirement '{0}'";
sema_static_assert_requirement_failed_msg = Error (2) "static assertion failed due to requirement '{0}': {1}";
sema_static_block_func = Error (0) "function declared in block scope cannot have 'static' storage class";
sema_static_data_member_reinit = Error (1) "static data member '{0}' already has an initializer";
sema_static_downcast_via_virtual = Error (3) "cannot cast {0} to {1} via virtual base {2}";
sema_static_float_init = WarningError [StaticFloatInit] (1) "in-class initializer for static data member of type {0} requires 'constexpr' specifier";
sema_static_float_init_gnu = ExtWarn [GnuStaticFloatInit] (1) "in-class initializer for static data member of type {0} is a GNU extension";
sema_static_local_in_extern_inline = Warning [StaticLocalInInline] (0) "non-constant static local variable in inline function may be different in different files";
sema_static_main = Error (0) "'main' is not allowed to be declared static";
sema_static_member_anon_class = Error (2) "static data member '{0}' not allowed in anonymous {1}";
sema_static_member_bad_init = Error (1) "static data member of type {0} must be initialized out of line";
sema_static_member_fn_quals = Error (1) "static member function cannot have '{0}' qualifier";
sema_static_member_init_not_ice = Error (0) "in-class initializer for static data member is not a constant expression";
sema_static_member_literal_init = Error (1) "in-class initializer for static data member of type {0} requires 'constexpr' specifier";
sema_static_member_local_class = Error (3) "static data member '{0}' not allowed in local {1} '{2}'";
sema_static_member_nonconst_init = Error (0) "non-const static data member must be initialized out of line";
sema_static_member_volatile_init = Error (0) "static const volatile data member must be initialized out of line";
sema_static_non_static = Error (1) "static declaration of '{0}' follows non-static declaration";
// [class.bit]/3 (WP-320)
sema_static_not_bitfield = Error (1) "static member '{0}' cannot be a bit-field";
sema_static_out_of_class = Error (0) "'static' can only be specified inside the class definition";
sema_static_overrides_virtual = Error (1) "'static' member function '{0}' overrides a virtual function in a base class";
sema_static_self_reference_in_init = Warning [StaticSelfInit] (1) "static variable {0} is suspiciously used within its own initialization";
sema_std_compare_member_form = Error (3) "standard library implementation of {0} is not supported; member '{1}' {2:does not have expected form|is missing}";
sema_std_compare_type_form = Error (2) "standard library implementation of {0} is not supported; the type {1:is not trivially copyable|does not have the expected form}";
sema_std_initializer_list_malformed = Error (1) "{0} layout not recognized. Must be a non-polymorphic class type with no bases and two fields: a 'const E *' and either another 'const E *' or a 'std::size_t'";
sema_std_source_location_impl_malformed = Error (0) "'std::source_location::__impl' must be standard-layout and have only two 'const char *' fields '_M_file_name' and '_M_function_name', and two integral fields '_M_line' and '_M_column'";
sema_std_source_location_impl_not_found = Error (0) "'std::source_location::__impl' was not found; it must be defined before '__builtin_source_location' is called";
sema_stmt_attribute_on_decl = Error (1) "'{0}' attribute cannot be applied to a declaration";
sema_stmt_attribute_precedence = Warning [IgnoredAttributes] (2) "statement attribute {0} has higher precedence than function attribute {1}";
sema_stmtexpr_file_scope = Error (0) "statement expression not allowed at file scope";
sema_storage_class_for_member = Error (0) "storage class specified for a member declaration";
// [class.static.data]/2 (WP-327)
sema_storage_class_for_static_member = Error (0) "static data member definition cannot specify a storage class";
sema_storage_class_on_typedef = Error (0) "'typedef' cannot be combined with a storage class";
sema_string_literal_operator_template = ExtWarn [GnuStringLiteralOperatorTemplate] (0) "string literal operator templates are a GNU extension";
sema_sub_ptr_compatible = Error (2) "{0} and {1} are not pointers to compatible types";
sema_sub_ptr_zero_size_types = Warning [PointerArith] (1) "subtraction of pointers to type {0} of zero size has undefined behavior";
sema_subscript_function_type = Error (1) "subscript of pointer to function type {0}";
sema_subscript_incomplete_type = Error (1) "subscript of pointer to incomplete type {0}";
sema_subscript_not_integer = Error (0) "array subscript is not an integer";
sema_subscript_sizeless_type = Error (1) "subscript of pointer to sizeless type {0}";
sema_subscript_svbool = Error (0) "subscript of svbool_t is not allowed";
sema_subscript_value = Error (0) "subscripted value is not an array, pointer, or vector";
sema_sve_bad_vector_size = Error (2) "invalid SVE vector size '{0}', must match value set by '-msve-vector-bits' ('{1}')";
sema_sve_bits_unsupported = Error (1) "{0} is only supported when '-msve-vector-bits=<bits>' is specified with a value of 128, 256, 512, 1024 or 2048";
sema_sve_fixed_sizeless_ambiguous = Error (2) "cannot combine fixed-length and sizeless SVE vectors in expression, result is ambiguous ({0} and {1})";
sema_sve_gnu_ambiguous = Error (2) "cannot combine GNU and SVE vectors in expression, result is ambiguous ({0} and {1})";
sema_sve_invalid_type = Error (2) "{0} attribute applied to non-SVE type {1}";
sema_sve_type_non_streaming = Error (1) "SVE vector type {0} cannot be used in a non-streaming function";
sema_sve_type_without_sve = Error (1) "SVE vector type {0} cannot be used in a target without sve";
// clang `err_swift_abi_parameter_wrong_type`,
// `err_swift_error_result_not_after_swift_context`,
// `err_swift_indirect_result_not_first`, `err_swift_param_attr_not_swiftcall`
// (WP-1745).
sema_swift_abi_parameter_wrong_type = Error (3) "'{0}' parameter must have pointer{1:| to unqualified pointer} type; type here is {2}";
sema_swift_async_bad_block_type = Error (1) "'swift_async' completion handler parameter must have block type returning 'void', type here is {0}";
sema_swift_async_bad_convention = Error (1) "first argument to {0} must be either 'none', 'swift_private', or 'not_swift_private'";
sema_swift_error_result_not_after_swift_context = Error (0) "'swift_error_result' parameter must follow 'swift_context' parameter";
sema_swift_indirect_result_not_first = Error (0) "'swift_indirect_result' parameters must be first parameters of function";
sema_swift_param_attr_not_swiftcall = Error (2) "'{0}' parameter can only be used with swiftcall{1: or swiftasynccall|} calling convention{1:|s}";
sema_switch_bool_condition = Warning [SwitchBool] (0) "switch condition has boolean value";
sema_switch_def_missing_case = WarningOff [SwitchEnum] (5) "{0:enumeration value {1} not explicitly handled in switch|enumeration values {1} and {2} not explicitly handled in switch|enumeration values {1}, {2}, and {3} not explicitly handled in switch|{4} enumeration values not explicitly handled in switch: {1}, {2}, {3}...}";
// [stmt.switch]/2, [conv.general]/5 (WP-364)
sema_switch_explicit_conversion = Error (2) "switch condition type {0} requires explicit conversion to {1}";
sema_switch_incomplete_class_type = Error (1) "switch condition has incomplete class type {0}";
sema_switch_into_protected_scope = Error (0) "cannot jump from switch statement to this case label";
sema_switch_missing_case = Warning [Switch] (5) "{0:enumeration value {1} not handled in switch|enumeration values {1} and {2} not handled in switch|enumeration values {1}, {2}, and {3} not handled in switch|{4} enumeration values not handled in switch: {1}, {2}, {3}...}";
sema_switch_missing_case_for_condition = Warning (1) "no case matching constant switch condition '{0}'";
sema_switch_missing_default = WarningOff [SwitchDefault] (0) "'switch' missing 'default' label";
sema_switch_multiple_conversions = Error (1) "multiple conversions from switch condition type {0} to an integral or enumeration type";
sema_switch_not_in_enum = Warning [Switch] (1) "case value not in enumerated type {0}";
sema_switch_unreachable_default = WarningOff [CoveredSwitchDefault] (0) "default label in switch which covers all enumeration values";
sema_sync_fetch_and_nand_semantics_change = Warning [SyncFetchAndNandSemanticsChanged] (0) "the semantics of this intrinsic changed with GCC version 4.4 - the newer semantics are provided here";
sema_tag_definition_of_typedef = Error (2) "definition of type '{0}' conflicts with {1:typedef|type alias} of the same name";
sema_tag_reference_non_tag = Error (3) "{0:non-struct type|non-class type|non-union type|non-enum type|typedef|type alias|template|alias template|template template argument} '{1}' cannot be referenced with the '{2}' specifier";
sema_tagless_friend_type_template = Error (0) "friend type templates must use an elaborated type";
sema_target_clone_doesnt_match = Error (0) "'target_clones' attribute does not match previous declaration";
sema_target_clone_duplicate_options = Warning [FunctionMultiversion] (0) "version list contains duplicate entries";
sema_target_clone_mixed_values = Warning [TargetClonesMixedSpecifiers] (0) "mixing 'target_clones' specifier mechanisms is permitted for GCC compatibility; use a comma separated sequence of string literals, or a string literal containing a comma-separated list of versions";
sema_target_clone_must_have_default = Error (0) "'target_clones' multiversioning requires a default target";
// clang `err_target_unsupported_type` (`checkTypeSupport`; WP-1804): {0}
// the declaration (`'x'`) or `expression`, {1} the type, {2} the target
// triple. The double space is clang's (the empty bit-size select).
sema_target_unsupported_type = Error (3) "{0} requires  {1} type support, but target '{2}' does not support it";
sema_temp_copy_no_viable = Error (2) "no viable constructor {0:copying variable|copying parameter|initializing template parameter|returning object|initializing statement expression result|throwing object|copying member subobject|copying array element|allocating object|copying temporary|initializing base subobject|initializing vector element|capturing value} of type {1}";
sema_temp_dtor_access = Error (2) "temporary of type {0} has {1:private|protected} destructor";
sema_temp_member_ref = Error (3) "{2:reference|backing array for 'std::initializer_list'} {1:|subobject of }member {0} {2:binds to|is} a temporary object whose lifetime would be shorter than the lifetime of the constructed object";
sema_temp_return_local = Error (0) "returning reference to local temporary object";
sema_template_arg_list_different_arity = Error (3) "{0:too few|too many} template arguments for {1:class template|function template|variable template|alias template|template template parameter|concept|template} '{2}'";
sema_template_arg_must_be_expr = Error (0) "template argument for non-type template parameter must be an expression";
sema_template_arg_must_be_template = Error (0) "template argument for template template parameter must be a class template or type alias template";
sema_template_arg_must_be_type = Error (0) "template argument for template type parameter must be a type";
sema_template_arg_must_be_type_suggest = Error (0) "template argument for template type parameter must be a type; did you forget 'typename'?";
sema_template_arg_not_address_of = Error (1) "non-type template argument for template parameter of pointer type {0} must have its address taken";
sema_template_arg_not_decl_ref = Error (0) "non-type template argument does not refer to any declaration";
sema_template_arg_not_pointer_to_member_form = Error (0) "non-type template argument is not a pointer to member constant";
sema_template_arg_not_valid_template = Error (1) "template argument does not refer to a {0:class or alias template|variable template|concept}, or template template parameter";
sema_template_arg_template_params_mismatch = Error (0) "template template argument has different template parameters than its corresponding template template parameter";
sema_template_c_linkage = Error (0) "templates must have C++ linkage";
sema_template_constraints_not_satisfied = Error (3) "constraints not satisfied for {0:class template|function template|variable template|alias template|template template parameter|template} '{1}' {2}";
sema_template_decl_in_local = Error (0) "templates cannot be declared inside of a local class";
sema_template_different_requires_clause = Error (0) "requires clause differs in template redeclaration";
sema_template_different_type_constraint = Error (0) "type constraint differs in template redeclaration";
sema_template_expansion_into_fixed_list = Error (1) "pack expansion used as argument for non-pack parameter of {0:alias template|concept}";
sema_template_implicit_instantiate_undefined = Error (1) "implicit instantiation of undefined template '{0}'";
sema_template_in_declaration_name = ExtWarn [TemplateInDeclarationName] (0) "'template' cannot be used after a declarative nested name specifier";
sema_template_instantiate_within_definition = Error (2) "{0:implicit|explicit} instantiation of template '{1}' within its own definition";
sema_template_kw_refers_to_non_template = Error (1) "'{0}' following the 'template' keyword does not refer to a template";
sema_template_kw_refers_to_type_template = Error (2) "'{0}' is expected to be a non-type template, but instantiated to a {1:class|type alias} template";
sema_template_nontype_parm_different_type = Error (2) "template non-type parameter has a different type {0} in template {1:|template parameter }redeclaration";
sema_template_outside_namespace_or_class = Error (0) "templates can only be declared in namespace or class scope";
sema_template_param_default_friend_template = Error (0) "default template argument not permitted on a friend template";
sema_template_param_default_redefined = Error (0) "template parameter redefines default argument";
// ----- WP-1500 (clang `err_template_parameter_default_template_member`)
sema_template_param_default_template_member = Error (0) "cannot add a default template argument to the definition of a member of a class template";
sema_template_param_different_kind = Error (1) "template parameter has a different kind in template {0:|template parameter }redeclaration";
sema_template_param_list_different_arity = Error (2) "{0:too few|too many} template parameters in template {1:|template parameter }redeclaration";
sema_template_param_missing_default = Error (0) "template parameter missing a default argument";
sema_template_param_pack_default_arg = Error (0) "template parameter pack cannot have a default argument";
sema_template_param_pack_not_last = Error (0) "template parameter pack must be the last template parameter";
sema_template_param_shadow = Error (1) "declaration of {0} shadows template parameter";
sema_template_parameter_pack_non_pack = Error (2) "{0:template type|non-type template|template template} parameter{1:| pack} conflicts with previous {0:template type|non-type template|template template} parameter{1: pack|}";
sema_template_params_for_non_template = Error (1) "template parameter list matching the non-templated nested type {0} should be empty ('template<>')";
sema_template_qualified_declarator_no_match = Error (1) "nested name specifier '{0}' for declaration does not refer into a class, class template or class template partial specialization";
sema_template_recursion_depth = Fatal (1) "recursive template instantiation exceeded maximum depth of {0}";
sema_template_requires_args = Error (2) "use of {0} {1} requires template arguments";
sema_template_spec_decl_friend = Error (0) "cannot declare an explicit specialization in a friend";
// ----- WP-1500 (clang `err_template_spec_default_arg`, an explicit specialization)
sema_template_spec_default_arg = Error (1) "default argument not permitted on an explicit specialization of function '{0}'";
sema_template_spec_extra_headers = WarningError [ExtraneousTemplateHead] (0) "extraneous template parameter list in template specialization";
// clang 19's `warn_template_spec_extra_headers`: a plain warning in no group (clang 22 made it the default-error `-Wextraneous-template-head`); chosen by sema from its compat level, not a `_19` mirror (the kind and group differ).
sema_template_spec_extra_headers_clang19 = Warning (0) "extraneous template parameter list in template specialization";
sema_template_spec_needs_header = Error (0) "template specialization requires 'template<>'";
sema_template_tag_noparams = Error (2) "extraneous 'template<>' in declaration of {0} '{1}'";
sema_template_template_param_no_params = Error (0) "template template parameter must have its own template parameters";
sema_template_template_param_not_at_least_as_constrained = Error (2) "template template argument {0} is more constrained than template template parameter {1}";
// ----- WP-1734 (clang `err_template_unnamed_class`; [temp.pre]/5, [dcl.pre]/5)
sema_template_unnamed_class = Error (0) "cannot declare a class template with no name";
sema_template_variable_noparams = Error (1) "extraneous 'template<>' in declaration of variable '{0}'";
// clang `err_tentative_def_incomplete_type` (C, end of the TU; WP-1286).
sema_tentative_def_incomplete_type = Error (1) "tentative definition has type {0} that is never completed";
// clang `warn_tentative_incomplete_array` (C23 6.9.2p5; WP-1286).
sema_tentative_incomplete_array = Warning [TentativeDefinitionArray] (0) "tentative array definition assumed to have one element";
// clang `ext_typecheck_decl_incomplete_type` (C23 6.9.2p3; WP-1286).
sema_tentative_static_incomplete_type = Warning [TentativeDefinitionIncompleteType] (1) "tentative definition of variable with internal linkage has incomplete non-array type {0}";
sema_this_bool_conversion = Warning [UndefinedBoolConversion] (0) "'this' pointer cannot be null in well-defined C++ code; pointer may be assumed to always convert to true";
sema_this_capture = Error (1) "'this' cannot be {0:|implicitly }captured in this context";
sema_this_null_compare = Warning [TautologicalUndefinedCompare] (1) "'this' pointer cannot be null in well-defined C++ code; comparison may be assumed to always evaluate to {0:true|false}";
sema_this_outside_member = Error (0) "invalid use of 'this' outside of a non-static member function";
sema_this_static_member_func = Error (1) "'this' cannot be{0:| implicitly} used in a static member function declaration";
// [basic.stc.thread]: GNU `__thread` / C11 `_Thread_local` (static TLS; WP-396)
sema_thread_dynamic_init = Error (0) "initializer for thread-local variable must be a constant expression";
// [dcl.stc]/4: `thread_local` on every declaration, of one kind (WP-396)
sema_thread_non_thread = Error (1) "thread-local declaration of '{0}' follows non-thread-local declaration";
sema_thread_nontrivial_dtor = Error (0) "type of thread-local variable has non-trivial destruction";
sema_thread_thread_different_kind = Error (2) "thread-local declaration of '{0}' with {1:static|dynamic} initialization follows declaration with {1:dynamic|static} initialization";
sema_three_way_vector_comparison = Error (0) "three-way comparison between vectors is not supported";
sema_throw_abstract = Error (1) "cannot throw an object of abstract type {0}";
sema_throw_disabled = Error (0) "cannot use 'throw' with exceptions disabled";
sema_throw_in_nothrow_func = Warning [Exceptions] (1) "'{0}' has a non-throwing exception specification but can still throw";
sema_throw_incomplete = Error (1) "cannot throw object of incomplete type {0}";
sema_throw_incomplete_ptr = Error (1) "cannot throw pointer to object of incomplete type {0}";
sema_throw_object_dtor_access = Error (2) "exception object of type {0} has {1:private|protected} destructor";
sema_too_many_reflections = Fatal (1) "too many reflections in one translation unit (the limit is {0})";
sema_trailing_requires_non_function = Error (0) "trailing requires clause can only be used when declaring a function";
sema_trailing_requires_non_template = Error (0) "non-templated function cannot have a requires clause";
sema_trailing_return_without_auto = Error (1) "function with trailing return type must specify return type 'auto', not {0}";
sema_transparent_union_field_mismatch = Warning [IgnoredAttributes] (3) "{0:alignment|size} of field '{1}' ({2} bits) does not match the {0:alignment|size} of the first field in transparent union; transparent_union attribute ignored";
sema_transparent_union_floating = Warning [IgnoredAttributes] (2) "first field of a transparent union cannot have {0:floating point|vector} type {1}; transparent_union attribute ignored";
sema_transparent_union_not_definition = Warning [IgnoredAttributes] (0) "transparent_union attribute can only be applied to a union definition; attribute ignored";
sema_transparent_union_zero_fields = Warning [IgnoredAttributes] (0) "transparent union definition must contain at least one field; transparent_union attribute ignored";
sema_try_disabled = Error (0) "cannot use 'try' with exceptions disabled";
sema_type_attribute_deprecated_on_decl = Warning [DeprecatedAttributes] (1) "applying attribute '{0}' to a declaration is deprecated; apply it to the type instead";
sema_type_attribute_wrong_type = Warning [IgnoredAttributes] (2) "{0} only applies to function types; type here is {1}";
sema_type_aware_allocator_missing_matching_operator = Error (3) "declaration of type aware '{0}' in {1} must have matching type aware '{2}'";
sema_type_aware_destroying_operator_delete = Error (0) "destroying delete is not permitted to be type aware";
sema_type_aware_new_delete_too_few_parameters = Error (3) "type aware {1:|destroying }'{0}' must have at least {2} parameters";
sema_type_aware_operator_delete_dependent_param_type = Error (4) "type aware {1:|destroying }'{0}' cannot take a dependent type as its {2} parameter; use {3} instead";
sema_type_aware_operator_delete_param_type = Error (4) "{2} parameter of type aware{1:| destroying} '{0}' must have type {3}";
sema_type_aware_operator_new_dependent_param_type = Error (4) "type aware '{0}' cannot take a dependent type as its {1} parameter; use {2} ({3}) instead";
sema_type_aware_operator_new_param_type = Error (4) "type aware '{0}' takes type {2} ({3}) as {1} parameter";
sema_type_constraint_missing_arguments = Error (1) "'{0}' requires more than 1 template argument; provide the remaining arguments explicitly to use it here";
sema_type_defined_in_alias_template = Error (1) "{0} cannot be defined in a type alias template";
sema_type_defined_in_condition = Error (1) "{0} cannot be defined in a condition";
sema_type_defined_in_enum = Error (1) "{0} cannot be defined in an enumeration";
sema_type_defined_in_for_range = Error (0) "types may not be defined in a for range declaration";
sema_type_defined_in_param_type = Error (1) "{0} cannot be defined in a parameter type";
sema_type_defined_in_result_type = Error (1) "{0} cannot be defined in the result type of a function";
sema_type_defined_in_type_specifier = Error (1) "{0} cannot be defined in a type specifier";
sema_type_trait_arity = Error (5) "type trait requires {0}{1:| or more} argument{2:|s}; have {3} argument{4:|s}";
sema_typecheck_compound_literal_vla = Error (0) "compound literal cannot be of variable-length array type";
sema_typecheck_decl_incomplete_type = Error (1) "variable has incomplete type {0}";
sema_typecheck_expect_scalar_operand = Error (1) "operand of type {0} where arithmetic or pointer type is required";
sema_typecheck_incomplete_array_needs_initializer = Error (0) "definition of variable with array type needs an explicit size or an initializer";
// C99 6.7.3p2 (WP-371)
sema_typecheck_invalid_restrict_not_pointer = Error (1) "restrict requires a pointer or reference ({0} is invalid)";
sema_typecheck_negative_array_size = Error (0) "array size is negative";
// [class.bit]/3 (WP-320)
sema_typedef_not_bitfield = Error (1) "typedef member '{0}' cannot be a bit-field";
sema_typedef_not_identifier = Error (0) "typedef name must be an identifier";
sema_typedef_template = Error (0) "a typedef cannot be a template";
sema_typedef_without_a_name = ExtWarn [MissingDeclarations] (0) "typedef requires a name";
sema_typeid_incomplete = Error (1) "'typeid' of incomplete type {0}";
sema_typeid_no_rtti = Error (0) "use of typeid requires -frtti";
// [expr.typeid]: a VLA has no `type_info` (clang
// `err_variably_modified_typeid`; WP-1739).
sema_typeid_variably_modified = Error (1) "'typeid' of variably modified type {0}";
// [dcl.type.class.deduct]/1: a typename-specifier naming a template
// outside a variable's declared type (clang `err_deduced_tst`, WP-958).
sema_typename_deduced_tst = Error (2) "typename specifier refers to {0:class template|function template|variable template|alias template|template template parameter|template} member in {1}; argument deduction not allowed here";
sema_typename_nested_not_found = Error (2) "no type named '{0}' in {1}";
sema_typename_nested_not_found_enable_if = Error (1) "no type named 'type' in {0}; 'enable_if' cannot be used to disable this declaration";
sema_typename_nested_not_found_requirement = Error (1) "failed requirement '{0}'; 'enable_if' cannot be used to disable this declaration";
sema_typename_nested_not_type = Error (2) "typename specifier refers to non-type member '{0}' in {1}";
sema_typename_refers_to_non_type_template = Error (0) "typename specifier refers to a non-type template";
sema_udl_no_operator = Error (2) "no matching literal operator for call to {0} with argument of type {1}";
sema_udl_no_operator_raw = Error (3) "no matching literal operator for call to {0} with argument of type {1} or {2}, and no matching literal operator template";
sema_udl_no_operator_string = Error (3) "no matching literal operator for call to {0} with arguments of types {1} and {2}, and no matching literal operator template";
// WP-954: clang `err_unavailable`, `err_unavailable_message`,
// `note_availability_specified_here` (unavailable).
sema_unavailable = Error (1) "'{0}' is unavailable";
sema_unavailable_msg = Error (2) "'{0}' is unavailable: {1}";
sema_undeclared_label = Error (1) "use of undeclared label '{0}'";
sema_undeclared_use = Error (1) "use of undeclared '{0}'";
sema_undeclared_var_use = Error (1) "use of undeclared identifier '{0}'";
sema_undeclared_var_use_suggest = Error (2) "use of undeclared identifier '{0}'; did you mean '{1}'?";
sema_undefined_inline = Warning [UndefinedInline] (1) "inline function '{0}' is not defined";
sema_undefined_inline_var = Error (1) "inline variable '{0}' is not defined";
sema_undefined_internal = Warning [UndefinedInternal] (2) "{0:function|variable} '{1}' has internal linkage but is not defined";
sema_undefined_internal_type = Error (2) "{0:function|variable} '{1}' is used but not defined in this translation unit, and cannot be defined in any other translation unit because its type does not have linkage";
// ----- WP-220 (-Wundefined-var-template; clang `InstantiateVariableDefinition`)
sema_undefined_var_template = Warning [UndefinedVarTemplate] (1) "instantiation of variable '{0}' required here, but no definition is available";
sema_underlying_type_of_incomplete_enum = Error (1) "cannot determine underlying type of incomplete enumeration type {0}";
sema_unexpanded_pack = Error (2) "{0} contains unexpanded parameter pack{1}";
sema_unexpected_namespace_name = Error (1) "unexpected namespace name {0}: expected expression";
sema_unexpected_typedef_ident = Error (1) "unexpected type name '{0}': expected expression";
sema_unimplemented_template_feature = Error (1) "kiln: not yet implemented: {0}";
sema_uninit_const_reference = WarningOff [UninitializedConstReference] (1) "variable {0} is uninitialized when passed as a const reference argument here";
sema_uninit_self_reference_in_init = Warning [Uninitialized] (1) "variable {0} is uninitialized when used within its own initialization";
sema_uninit_self_reference_in_reference_init = Warning [Uninitialized] (1) "reference {0} is not yet bound to a value when used within its own initialization";
// ----- WP-862 (flow-based -Wuninitialized; clang `AnalysisBasedWarnings.cpp` `DiagUninitUse`)
sema_uninit_var = WarningOff [Uninitialized] (2) "variable {0} is uninitialized when {1:used here|captured by block}";
sema_uninitialized_member_for_assign = Error (3) "cannot define the implicit copy assignment operator for {0}, because non-static {1:reference|const} member {2} cannot use copy assignment operator";
sema_union_has_base = Error (0) "unions cannot have base classes";
sema_union_member_reference = Error (2) "union member '{0}' has reference type {1}";
sema_union_virtual = Error (0) "unions cannot have virtual functions";
sema_unknown_assumption = Warning [UnknownAssumption] (1) "unknown assumption string '{0}'; attribute is potentially ignored";
sema_unknown_sanitizer_ignored = Warning [UnknownSanitizers] (1) "unknown sanitizer '{0}' ignored";
sema_unknown_target_clones_cpu = Warning [IgnoredAttributes] (1) "unsupported CPU '{0}' in the 'target_clones' attribute string; 'target_clones' attribute ignored";
sema_unknown_target_cpu = Warning [IgnoredAttributes] (1) "unknown CPU '{0}' in the 'target' attribute string; 'target' attribute ignored";
sema_unknown_target_tune_cpu = Warning [IgnoredAttributes] (1) "unknown tune CPU '{0}' in the 'target' attribute string; 'target' attribute ignored";
sema_unknown_typename = Error (1) "unknown type name '{0}'";
sema_unknown_visibility = Warning [IgnoredAttributes] (1) "unknown visibility '{0}'";
sema_unknown_warning_group = Error (1) "unknown warning group '{0}'";
sema_unneeded_internal_decl = WarningOff [UnneededInternalDeclaration] (2) "{0:function|variable} {1} is not needed and will not be emitted";
sema_unreachable_association = Warning [UnreachableCodeGenericAssoc] (2) "due to lvalue conversion of the controlling expression, association of type {0} will never be selected because it is {1:of array type|qualified}";
sema_unreachable_code = WarningOff [UnreachableCode] (0) "code will never be executed";
sema_unreachable_code_break = WarningOff [UnreachableCodeBreak] (0) "'break' will never be executed";
sema_unreachable_code_return = WarningOff [UnreachableCodeReturn] (0) "'return' will never be executed";
sema_unreachable_fallthrough_attr = WarningOff [UnreachableCodeFallthrough] (0) "fallthrough annotation in unreachable code";
sema_unreachable_loop_increment = WarningOff [UnreachableCodeLoopIncrement] (0) "loop will run at most once (loop increment never executed)";
sema_unsigned_abs = Warning [AbsoluteValue] (1) "taking the absolute value of unsigned type {0} has no effect";
sema_unsupported_fmv_feature = Warning [IgnoredAttributes] (1) "unsupported '{0}' in the 'target_version' attribute string; 'target_version' attribute ignored";
sema_unsupported_friend = Warning [UnsupportedFriend] (2) "dependent nested name specifier '{0}' for friend class declaration is not supported; turning off access control for '{1}'";
sema_unsupported_friend_template = Warning [UnsupportedFriend] (1) "dependent nested name specifier '{0}' for friend template declaration is not supported; ignoring this friend declaration";
sema_unsupported_lifetime_extension = Warning [Dangling] (1) "lifetime extension of {0:temporary|backing array of initializer list} created by aggregate initialization using a default member initializer is not yet supported; lifetime of {0:temporary|backing array} will end at the end of the full-expression";
sema_unsupported_string_concat = Error (0) "unsupported non-standard concatenation of string literals";
sema_unsupported_target_attribute = Warning [IgnoredAttributes] (1) "unsupported '{0}' in the 'target' attribute string; 'target' attribute ignored";
sema_unsupported_target_clones_feature = Warning [IgnoredAttributes] (1) "unsupported '{0}' in the 'target_clones' attribute string; 'target_clones' attribute ignored";
sema_unused_but_set_parameter = WarningOff [UnusedButSetParameter] (1) "parameter {0} set but not used";
sema_unused_but_set_variable = WarningOff [UnusedButSetVariable] (1) "variable {0} set but not used";
sema_unused_call = Warning [UnusedValue] (1) "ignoring return value of function declared with {0} attribute";
sema_unused_comma_left_operand = Warning [UnusedValue] (0) "left operand of comma operator has no effect";
sema_unused_comparison = Warning [UnusedComparison] (1) "{0:equality|inequality|relational|three-way} comparison result unused";
sema_unused_const_variable = WarningOff [UnusedConstVariable] (1) "unused variable {0}";
sema_unused_constructor = Warning [UnusedValue] (1) "ignoring temporary created by a constructor declared with {0} attribute";
sema_unused_constructor_msg = Warning [UnusedValue] (2) "ignoring temporary created by a constructor declared with {0} attribute: {1}";
sema_unused_exception_param = WarningOff [UnusedExceptionParameter] (1) "unused exception parameter {0}";
sema_unused_expr = Warning [UnusedValue] (0) "expression result unused";
sema_unused_lambda_capture = WarningOff [UnusedLambdaCapture] (2) "lambda capture {0} is not {1:used|required to be captured for this use}";
sema_unused_result = Warning [UnusedResult] (1) "ignoring return value of function declared with {0} attribute";
sema_unused_result_msg = Warning [UnusedResult] (2) "ignoring return value of function declared with {0} attribute: {1}";
sema_unused_result_typedef = Warning [IgnoredAttributes] (1) "{0} attribute ignored when applied to a typedef; consider using '__attribute__((warn_unused_result))' or '[[clang::warn_unused_result]]' instead";
sema_unused_return_type = Warning [UnusedValue] (3) "ignoring {0:return value|temporary} of type {1} declared with {2} attribute";
sema_unused_return_type_msg = Warning [UnusedValue] (4) "ignoring {0:return value|temporary} of type {1} declared with {2} attribute: {3}";
sema_unused_variable = WarningOff [UnusedVariable] (1) "unused variable {0}";
sema_unused_variable_template = WarningOff [UnusedTemplate] (1) "unused variable template {0}";
sema_unused_voidptr = Warning [UnusedValue] (0) "expression result unused; should this cast be to 'void'?";
sema_use_deleted_function = Error (1) "attempt to use a deleted function{0}";
sema_use_of_empty_using_if_exists = Error (0) "reference to unresolved using declaration";
sema_use_out_of_scope_declaration = ExtWarn [OutOfScopeFunction] (2) "use of out-of-scope declaration of {0}{1:| whose type is not compatible with that of an implicit declaration}";
sema_use_with_wrong_tag = Error (1) "use of '{0}' with tag type that does not match previous declaration";
sema_used_but_marked_unused = WarningOff [UsedButMarkedUnused] (1) "'{0}' was marked unused but was used";
sema_user_literal_reserved = Warning [UserDefinedLiterals] (2) "user-defined literal suffixes {0:<ERROR>|not starting with '_'|containing '__'} are reserved{1:; no literal will invoke this operator|}";
sema_using_decl_can_not_refer_to_class_member = Error (0) "using declaration cannot refer to class member";
sema_using_decl_can_not_refer_to_namespace = Error (0) "using declaration cannot refer to a namespace";
sema_using_decl_conflict = Error (0) "target of using declaration conflicts with declaration already in scope";
sema_using_decl_conflict_reverse = Error (0) "declaration conflicts with target of using declaration already in scope";
sema_using_decl_constructor = Error (0) "using declaration cannot refer to a constructor";
sema_using_decl_constructor_not_in_direct_base = Error (2) "{0} is not a direct base of {1}, cannot inherit constructors";
// [namespace.udecl], [temp.variadic] (WP-4920; clang
// `err_using_decl_empty_pack`, "%select{|member}0 using declaration %1
// instantiates to an empty pack"; the leading space when `{0} == 0` matches
// clang 19 and 22).
sema_using_decl_empty_pack = Error (2) "{0:|member} using declaration '{1}' instantiates to an empty pack";
sema_using_decl_friend = Error (0) "cannot befriend target of using declaration";
sema_using_decl_nested_name_specifier_is_not_class = Error (1) "using declaration in class refers into '{0}', which is not a class";
sema_using_decl_not_base_class = Error (2) "using declaration refers into '{0}', which is not a base class of '{1}'";
sema_using_decl_redeclaration = Error (0) "redeclaration of using declaration";
// [temp.variadic]/5, [namespace.udecl]/8 (WP-1733): a block-scope
// using-declarator pack expansion of more than one element (clang
// `err_using_decl_redeclaration_expansion`).
sema_using_decl_redeclaration_expansion = Error (0) "using declaration pack expansion at block scope produces multiple values";
sema_using_decl_refers_to_own_class = Error (0) "using declaration refers to its own class";
// [temp.res.general]/5 (clang `err_using_dependent_value_is_type`).
sema_using_dependent_value_is_type = Error (0) "dependent using declaration resolved to type without 'typename'";
sema_using_enum_incomplete = Error (1) "enumeration '{0}' is incomplete";
sema_using_enum_is_dependent = Error (0) "using-enum cannot name a dependent type";
sema_using_enum_not_enum = Error (1) "'{0}' is not an enumerated type";
sema_using_enum_unknown_typename = Error (1) "unknown type name {0}";
sema_using_requires_qualname = Error (0) "using declaration requires a qualified name";
sema_using_typename_non_type = Error (0) "'typename' keyword used on a non-type";
sema_va_arg_abstract = Error (1) "second argument to 'va_arg' is of abstract type {0}";
sema_va_arg_incomplete = Error (1) "second argument to 'va_arg' is of incomplete type {0}";
sema_va_arg_never_compatible = Warning [Varargs] (2) "second argument to 'va_arg' is of promotable type {0}; this va_arg has undefined behavior because arguments will be promoted to {1}";
sema_va_arg_not_pod = WarningError [NonPodVarargs] (1) "second argument to 'va_arg' is of non-POD type {0}";
sema_va_arg_not_va_list = Error (1) "first argument to 'va_arg' is of type {0} and not 'va_list'";
sema_va_start_fixed_function = Error (0) "'va_start' used in function with fixed args";
sema_va_start_not_last_named_param = Warning [Varargs] (0) "second argument to 'va_start' is not the last non-variadic parameter";
sema_va_start_not_last_named_param_19 = Warning [Varargs] (0) "second argument to 'va_start' is not the last named parameter";
sema_va_start_outside_function = Error (0) "'va_start' cannot be used outside a function";
sema_va_start_type_is_undefined = Warning [Varargs] (1) "passing {0:an object that undergoes default argument promotion|an object of reference type|a parameter declared with the 'register' keyword} to 'va_start' has undefined behavior";
// clang `err_va_start_used_in_wrong_abi_function` on a non-Windows target (WP-808)
sema_va_start_wrong_abi = Error (0) "'va_start' used in Win64 ABI function";
sema_value_init_for_array_type = Error (0) "array types cannot be value-initialized";
sema_var_instantiates_to_function = Error (2) "{0:variable|static data member} instantiated with function type {1}";
sema_var_partial_spec_redecl_scope = Error (2) "variable template partial specialization of '{0}' not in a namespace enclosing '{1}'";
sema_var_spec_not_in_enclosing_ns = Error (2) "variable template specialization of '{0}' not in a namespace enclosing '{1}'";
sema_var_template_spec_type = Error (4) "type {2} of {0:explicit instantiation|explicit specialization|partial specialization|redeclaration} of '{1}' does not match expected type {3}";
sema_vararg_copy_recursive = Error (1) "cannot pass object of type {0} through an ellipsis: its copy selects a variadic constructor that would copy it through the ellipsis again";
sema_variable_sized_type_in_struct = ExtWarn [GnuVariableSizedTypeNotAtEnd] (2) "field '{0}' with variable sized type {1} not at the end of a struct or class is a GNU extension";
sema_variably_modified_template_arg = Error (1) "variably modified type {0} cannot be used as a template argument";
sema_vector_element_sizes_not_equal = WarningError [VecElemSize] (2) "vector operands do not have the same elements sizes ({0} and {1})";
sema_vector_implicit_truncation = Error (3) "cannot convert between {0:scalar|vector} type {1} and vector type {2} as implicit conversion would cause truncation";
sema_vector_invalid_element_type = Error (1) "invalid vector element type {0}";
sema_vector_lengths_not_equal = Error (2) "vector operands do not have the same number of elements ({0} and {1})";
sema_vector_mode_deprecated = Warning [DeprecatedAttributes] (0) "specifying vector types with the 'mode' attribute is deprecated; use the 'vector_size' attribute instead";
sema_vector_not_convertible = Error (2) "cannot convert between vector values of different size ({0} and {1})";
sema_vector_not_convertible_non_scalar = Error (2) "cannot convert between vector and non-scalar values ({0} and {1})";
sema_vector_size_not_multiple = Error (0) "vector size not an integral multiple of component size";
sema_vector_size_too_large = Error (0) "vector size too large";
sema_vector_zero_size = Error (0) "zero vector size";
sema_virt_spec_hides_virtual = Error (2) "non-virtual member function marked '{0}' hides virtual member {1:function|functions}";
sema_virt_spec_not_virtual = Error (1) "only virtual member functions can be marked '{0}'";
// [temp.mem]/3 (WP-294)
sema_virtual_member_function_template = Error (0) "'virtual' cannot be specified on member function templates";
sema_virtual_not_member_fn = Error (0) "'virtual' can only appear on non-static member functions";
sema_virtual_out_of_class = Error (0) "'virtual' can only be specified inside the class definition";
// [class.virtual]/6 (WP-294)
sema_virtual_requires_clause = Error (0) "virtual function cannot have a requires clause";
sema_visibility_pop_mismatch = Error (0) "#pragma visibility pop with no matching #pragma visibility push";
sema_visibility_push_mismatch = Error (0) "#pragma visibility push with no matching #pragma visibility pop";
sema_vla_c99_extension = Extension [VlaExtension] (0) "variable length arrays are a C99 feature";
sema_vla_cxx_extension = ExtWarn [VlaCxxExtension] (0) "variable length arrays in C++ are a Clang extension";
sema_vla_cxx_extension_gnu = Extension [VlaCxxExtension] (0) "variable length arrays in C++ are a Clang extension";
sema_vla_decl_in_file_scope = Error (0) "variable length array declaration not allowed at file scope";
sema_vla_extern_linkage = Error (0) "variable length array declaration cannot have 'extern' linkage";
sema_vla_folded_to_constant = ExtWarn [GnuFoldingConstant] (0) "variable length array folded to constant array as an extension";
// [dcl.fct.def.coroutine] (clang `err_vla_in_coroutine_unsupported`; WP-1374)
sema_vla_in_coroutine_unsupported = Error (0) "variable length arrays in a coroutine are not supported";
// [temp.deduct.general]/8 (clang `err_vla_in_sfinae`; WP-1745)
sema_vla_in_sfinae = Error (0) "variable length array cannot be formed in a SFINAE context";
sema_vla_no_init = Error (0) "variable-sized object may not be initialized";
sema_vla_static_storage = Error (0) "variable length array declaration cannot have 'static' storage duration";
sema_vla_used = WarningOff [Vla] (0) "variable length array used";
sema_vm_decl_in_file_scope = Error (0) "variably modified type declaration not allowed at file scope";
sema_vm_func_decl = Error (0) "function declaration cannot have variably modified type";
sema_void_only_param = Error (0) "'void' must be the first and only parameter if specified";
sema_void_param_qualified = Error (0) "'void' as parameter must not have type qualifiers";
sema_void_var = Error (1) "variable has incomplete type {0}";
sema_weak_identifier_undeclared = Warning (1) "weak identifier '{0}' never declared";
// C++11 removed the string literal to `char*` conversion; clang keeps it
// as an extension (`ext_deprecated_string_literal_conversion`).
sema_writable_string_conversion = ExtWarn [WritableStrings] (1) "ISO C++11 does not allow conversion from string literal to {0}";
sema_x86_builtin_32_bit_only = Error (0) "this builtin is only available on 32-bit targets";
sema_x86_invalid_rounding = Error (0) "invalid rounding argument";
sema_x86_invalid_scale = Error (0) "scale argument must be 1, 2, 4, or 8";
sema_x86_tile_duplicate = Error (0) "tile arguments must refer to different tiles";
sema_zero_array_size_sfinae = Error (0) "zero-length arrays are not permitted in C++";
sema_zero_length_array = Extension [ZeroLengthArray] (0) "zero size arrays are an extension";

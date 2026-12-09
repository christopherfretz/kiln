// Diagnostic ids `sema_n*` to `sema_r*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

sema_naked_non_asm_stmt = Error (0) "non-ASM statement in naked function is not supported";
// ----- WP-197 (DR482 namespace extra qualification; ambiguous member types)
sema_namespace_member_extra_qualification = Warning [ExtraQualification] (1) "extra qualification on member '{0}'";
sema_need_header_before_typeid = Error (0) "you need to include <typeinfo> or import std before using the 'typeid' operator";
sema_need_header_before_typeid_19 = Error (0) "you need to include <typeinfo> before using the 'typeid' operator";
// ----- WP-558 (clang `err_attribute_bad_neon_vector_size`)
sema_neon_vector_bad_size = Error (0) "Neon vector size must be 64 or 128 bits";
sema_nested_name_spec_non_tag = Error (1) "type {0} cannot be used prior to '::' because it has no members";
// ----- WP-1500 (a parenthesized array new initializer before C++20, P0960)
sema_new_array_init_args = Error (0) "array 'new' cannot have initialization arguments";
sema_new_array_of_auto = Error (0) "cannot allocate array of 'auto'";
sema_new_array_size_unknown = Error (0) "array size must be specified in new expression with no initializer";
sema_new_array_size_unknown_from_init = Error (0) "cannot determine allocated array size from initializer";
// ----- WP-1135 (clang `err_auto_new_deduction_failure`)
sema_new_auto_incompatible_arg = Error (2) "new expression for type {0} has incompatible constructor argument of type {1}";
sema_new_auto_multiple_args = Error (1) "new expression for type {0} contains multiple constructor arguments";
sema_new_auto_requires_ctor_arg = Error (1) "new expression for type {0} requires a constructor argument";
sema_new_dangling_initializer_list = Warning [DanglingInitializerList] (1) "array backing {0:initializer list subobject of the allocated object|the allocated initializer list} will be destroyed at the end of the full-expression";
sema_new_dangling_reference = Warning [DanglingField] (0) "temporary bound to reference member of allocated object will be destroyed at the end of the full-expression";
sema_new_function_type = Error (1) "cannot allocate function type {0} with new";
sema_new_incomplete_type = Error (1) "allocation of incomplete type {0}";
// clang: an ExtWarn with no group (kiln prints ExtWarn as -Wpedantic).
sema_new_paren_array_nonconst = Warning (0) "when type is in parentheses, array cannot have dynamic size";
sema_new_reference_type = Error (1) "cannot allocate reference type {0} with new";
sema_new_returns_null = Warning [NewReturnsNull] (2) "'{0}' should not return a null pointer unless it is declared 'throw()'{1:| or 'noexcept'}";
sema_no_builtin_defaulted_deleted = Error (1) "{0} attribute has no effect on defaulted or deleted functions";
sema_no_builtin_invalid_name = Warning [InvalidNoBuiltinNames] (2) "'{0}' is not a valid builtin name for {1}";
sema_no_builtin_non_definition = Error (1) "{0} attribute is permitted on definitions only";
sema_no_builtin_wildcard_with_name = Error (1) "empty {0} cannot be composed with named ones";
sema_no_call_operator = Error (1) "type {0} does not provide a call operator";
sema_no_declarators = ExtWarn [MissingDeclarations] (0) "declaration does not declare anything";
sema_no_declarators_error = Error (0) "declaration does not declare anything";
sema_no_matching_local_friend = Error (0) "cannot define friend function in a local class definition";
sema_no_matching_local_friend_19 = Error (0) "no matching function found in local scope";
sema_no_matching_local_friend_suggest = Error (2) "cannot define friend function '{0}' in a local class definition; did you mean '{1}'?";
sema_no_matching_local_friend_suggest_19 = Error (2) "no matching function '{0}' found in local scope; did you mean '{1}'?";
sema_no_member = Error (2) "no member named '{0}' in {1}";
sema_no_member_template = Error (2) "no template named '{0}' in {1}";
sema_no_member_template_suggest = Error (3) "no template named '{0}' in {1}; did you mean simply '{2}'?";
sema_no_subscript_operator = Error (1) "type {0} does not provide a subscript operator";
sema_no_suitable_delete_member = Error (2) "no suitable member {0} in {1}";
sema_no_template_named = Error (1) "no template named '{0}'";
sema_no_template_suggest = Error (2) "no template named '{0}'; did you mean '{1}'?";
sema_no_viable_conversion = Error (2) "no viable conversion from {0} to {1}";
sema_no_viable_conversion_return = Error (2) "no viable conversion from returned value of type {0} to function return type {1}";
sema_no_viable_destructor = Error (1) "no viable destructor found for class {0}";
sema_nocf_check_ignored = Warning [IgnoredAttributes] (0) "'nocf_check' attribute ignored; use -fcf-protection to enable the attribute";
sema_non_aligned_allocation_function = Warning [CoroNonAlignedAllocationFunction] (1) "under -fcoro-aligned-allocation, the non-aligned allocation function for the promise type {0} has higher precedence than the global aligned allocation function";
sema_non_bool_atomic_constraint = Error (1) "atomic constraint must be of type 'bool' (found {0})";
sema_non_c_typedef_for_linkage = ExtWarn [NonCTypedefForLinkage] (1) "anonymous non-C-compatible type given name for linkage purposes by {0:typedef|alias} declaration; add a tag name here";
sema_non_constant_constraint = Error (0) "substitution into constraint expression resulted in a non-constant expression";
sema_non_extern_extern = Error (1) "non-extern declaration of '{0}' follows extern declaration";
sema_non_object_not_modifiable = Error (1) "non-object type {0} is not assignable";
sema_non_pod_vararg = WarningError [NonPodVarargs] (2) "cannot pass object of non-trivial type {0} through variadic {1:function|block|method|constructor}; call will abort at runtime";
sema_non_static_static = Error (1) "non-static declaration of '{0}' follows static declaration";
// clang `err_non_temp_friend_decl_with_requires_clause_must_be_def` ([temp.friend]/9, WP-1164)
sema_non_temp_friend_decl_with_requires_clause_must_be_def = Error (0) "non-template friend declaration with a requires clause must be a definition";
sema_non_template_in_template_id = Error (1) "'{0}' does not name a template but is followed by template arguments";
sema_non_thread_thread = Error (1) "non-thread-local declaration of '{0}' follows thread-local declaration";
sema_non_type_template_arg_subobject = Error (1) "non-type template argument refers to subobject '{0}'";
sema_nonconst_member_fn_ptr = Error (0) "cannot create a non-constant pointer to member function";
sema_nondeterministic_value_arg = Error (1) "1st argument must be a vector, integer or floating-point type (was {0})";
sema_nondeterministic_value_arg_19 = Error (1) "1st argument must be a vector, integer or floating point type (was {0})";
sema_nonlocal_sizeless = Error (1) "non-local variable with sizeless type {0}";
// [dcl.fct]/6 (clang `err_invalid_qualified_function_type`)
sema_nonmember_fn_quals = Error (1) "non-member function cannot have '{0}' qualifier";
sema_nonnull_expr_compare = Warning [TautologicalPointerCompare] (3) "comparison of nonnull {0:function call|parameter} '{1}' {2:not |}equal to a null pointer is '{2:true|false}' on first encounter";
sema_nonstatic_member_out_of_line = Error (0) "non-static data member defined out-of-line";
sema_nontemporal_bad_pointee = Error (1) "address argument to nontemporal builtin must be a pointer to integer, float, pointer, or a vector of such types ({0} invalid)";
sema_nontemporal_not_pointer = Error (1) "address argument to nontemporal builtin must be a pointer ({0} invalid)";
sema_nonviable_condition_no_candidates = Error (2) "cannot convert {0} to {1} without a conversion operator";
sema_nonviable_conversion_incomplete = Error (2) "no viable conversion from {0} to incomplete type {1}";
sema_noreturn_lambda_has_return_expr = Error (0) "lambda declared 'noreturn' should not return";
sema_noreturn_non_function = Error (0) "'_Noreturn' can only appear on functions";
sema_not_a_template = Error (1) "{0} is not a template";
sema_not_assignable = Error (0) "expression is not assignable";
sema_not_contextually_convertible_to_bool = Error (1) "value of type {0} is not contextually convertible to 'bool'";
sema_not_found_by_two_phase_lookup = Error (1) "call to function '{0}' that is neither visible in the template definition nor found by argument-dependent lookup";
sema_not_tag_in_scope = Error (3) "no {0:struct|interface|union|class|enum} named '{1}' in {2}";
sema_nothrow_conflicts_exc_spec = Warning [IgnoredAttributes] (0) "'nothrow' attribute conflicts with exception specification; attribute ignored";
// A non-type template parameter whose substituted argument is a type or a
// template, with no earlier error (WP-1740; spec/sema-templates.md §5.4):
// the argument list was checked when it was formed, so this is a
// substitution invariant, never a silent drop.
sema_nttp_arg_not_value = Error (1) "kiln: internal error: the argument substituted for non-type template parameter '{0}' is not a value";
sema_nttp_bad_type = Error (1) "a non-type template parameter cannot have type {0}";
sema_nttp_bad_type_before_cxx20 = Error (1) "a non-type template parameter cannot have type {0} before C++20";
sema_nttp_deduction_failed = Error (3) "non-type template parameter '{0}' with type {1} has incompatible initializer of type {2}";
sema_nttp_incomplete = Error (1) "non-type template parameter has incomplete type {0}";
sema_nttp_non_literal = Error (1) "non-type template parameter has non-literal type {0}";
sema_nttp_not_structural = Error (1) "type {0} of non-type template parameter is not a structural type";
sema_nttp_rvalue_ref = Error (1) "non-type template parameter has rvalue reference type {0}";
// A converted non-type template argument value no expression stands for,
// with no earlier error (WP-1740; spec/sema-templates.md §5.4).
sema_nttp_value_no_expression = Error (1) "kiln: internal error: no expression stands for the non-type template argument of type {0}";
sema_null_arg = Warning [NonNull] (0) "null passed to a callee that requires a non-null argument";
sema_null_conversion = Warning [NullConversion] (2) "implicit conversion of {0} constant to {1}";
sema_null_in_arithmetic = Warning [NullArithmetic] (0) "use of NULL in arithmetic operation";
sema_null_in_comparison = Warning [NullArithmetic] (2) "comparison between NULL and non-pointer {0:({1} and NULL)|(NULL and {1})}";
sema_null_pointer_compare = Warning [TautologicalPointerCompare] (3) "comparison of {0:address of|function|array} '{1}' {2:not |}equal to a null pointer is always {2:true|false}";
sema_nullability_conflicting = Error (2) "nullability specifier '{0}' conflicts with existing specifier '{1}'";
sema_nullability_declspec = WarningError [NullabilityDeclspec] (3) "nullability specifier '{0}' cannot be applied to non-pointer type {1}; did you mean to apply the specifier to the {2:pointer|block pointer|member pointer|function pointer|member function pointer}?";
sema_nullability_duplicate = Warning [Nullability] (1) "duplicate nullability specifier '{0}'";
sema_nullability_mismatched_redecl = Warning [Nullability] (2) "nullability specifier '{0}' conflicts with existing specifier '{1}'";
sema_nullability_nonpointer = Error (2) "nullability specifier '{0}' cannot be applied to non-pointer type {1}";
sema_offsetof_array_type = Error (1) "offsetof requires array type, {0} invalid";
sema_offsetof_bitfield = Error (1) "cannot compute offset of bit-field '{0}'";
sema_offsetof_field_of_virtual_base = Error (0) "invalid application of 'offsetof' to a field of a virtual base";
sema_offsetof_incomplete_type = Error (1) "offsetof of incomplete type {0}";
sema_offsetof_non_standard_layout = ExtWarn [InvalidOffsetof] (1) "'offsetof' on non-standard-layout type {0}";
sema_offsetof_non_standard_layout_19 = ExtWarn [InvalidOffsetof] (1) "offset of on non-standard-layout type {0}";
sema_offsetof_record_type = Error (1) "offsetof requires struct, union, or class type, {0} invalid";
sema_only_enums_have_underlying = Error (0) "only enumeration types have underlying types";
sema_operator_arrow_depth_exceeded = Error (2) "use of 'operator->' on type {0} would invoke a sequence of more than {1} 'operator->' calls";
sema_operator_arrow_not_pointer = Error (1) "member reference type {0} is not a pointer";
sema_operator_delete_dependent_param_type = Error (2) "'{0}' cannot take a dependent type as its 1st parameter; use {1} instead";
sema_operator_delete_dependent_param_type_19 = Error (2) "'{0}' cannot take a dependent type as first parameter; use {1} instead";
sema_operator_delete_param_type = Error (2) "1st parameter of '{0}' must have type {1}";
sema_operator_delete_param_type_19 = Error (2) "first parameter of '{0}' must have type {1}";
sema_operator_new_default_arg = Error (1) "parameter of '{0}' cannot have a default argument";
sema_operator_new_delete_dependent_result_type = Error (2) "'{0}' cannot have a dependent return type; use {1} instead";
sema_operator_new_delete_in_namespace = Error (1) "'{0}' cannot be declared inside a namespace";
sema_operator_new_delete_invalid_result_type = Error (2) "'{0}' must return type {1}";
sema_operator_new_delete_static = Error (1) "'{0}' cannot be declared static in global scope";
sema_operator_new_delete_template_too_few_parameters = Error (1) "'{0}' template must have at least two parameters";
sema_operator_new_delete_too_few_parameters = Error (1) "'{0}' must have at least one parameter";
sema_operator_new_dependent_param_type = Error (2) "'{0}' cannot take a dependent type as its 1st parameter; use size_t ({1}) instead";
sema_operator_new_dependent_param_type_19 = Error (2) "'{0}' cannot take a dependent type as first parameter; use size_t ({1}) instead";
sema_operator_new_param_type = Error (2) "'{0}' takes type size_t ({1}) as 1st parameter";
sema_operator_new_param_type_19 = Error (2) "'{0}' takes type size_t ({1}) as first parameter";
sema_operator_overload_default_arg = Error (1) "parameter of overloaded '{0}' cannot have a default argument";
sema_operator_overload_must_be = Error (4) "overloaded '{0}' must be a {1:unary|binary|unary or binary} operator (has {2} parameter{3:|s})";
sema_operator_overload_must_be_member = Error (1) "overloaded '{0}' must be a non-static member function";
sema_operator_overload_needs_class_or_enum = Error (1) "overloaded '{0}' must have at least one parameter of class or enumeration type";
sema_operator_overload_post_incdec_must_be_int = Error (2) "parameter of overloaded post-{1:increment|decrement} operator must have type 'int' (not {0})";
sema_operator_overload_static = Error (1) "overloaded '{0}' cannot be a static member function";
// WP-1630: clang ext_operator_overload_static (P1169R4, P2589R1) before C++23.
sema_operator_overload_static_cxx23 = ExtWarn [Cxx23Extensions] (1) "declaring overloaded '{0}' as 'static' is a C++23 extension";
// WP-1630: clang err_operator_overload_must_be_unary_or_binary for `operator[]` before C++23 (P2128R6).
sema_operator_overload_subscript_params = Error (2) "overloaded '{0}' cannot have {1:no|a defaulted|more than one} parameter before C++23";
sema_operator_overload_variable = Error (1) "'{0}' cannot be the name of a variable or data member";
sema_operator_overload_variadic = Error (1) "overloaded '{0}' cannot be variadic";
sema_ordered_pointer_zero = Error (2) "ordered comparison between pointer and zero ({0} and {1})";
// WP-1835: clang `ext_out_of_line_declaration` (DefaultError).
sema_out_of_line_declaration = WarningError [OutOfLineDeclaration] (0) "out-of-line declaration of a member must be a definition";
sema_out_of_line_default_deletes = Error (1) "defaulting this {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} would delete it after its first declaration";
sema_overflow_builtin_int = Error (1) "operand argument to overflow builtin must be an integer type ({0} invalid)";
sema_overflow_builtin_ptr_int = Error (1) "result argument to overflow builtin must be a pointer to a non-const integer type ({0} invalid)";
// WP-1549: GCC's `__builtin_*_overflow_p` (GCC: "argument 3 ... has
// boolean type" / "has enumerated type" / "does not have integral type").
sema_overflow_p_builtin_result = Error (1) "result argument to overflow builtin must be an integer type other than 'bool' or an enumeration ({0} invalid)";
sema_override_exception_spec = Error (0) "exception specification of overriding function is more lax than base version";
sema_override_exception_spec_ext = ExtWarn [MicrosoftExceptionSpec] (0) "exception specification of overriding function is more lax than base version";
sema_override_not_overriding = Error (1) "'{0}' marked 'override' but does not override any member functions";
sema_override_return_differs = Error (3) "virtual function '{0}' has a different return type ({1}) than the function it overrides (which has return type {2})";
sema_overrides_final = Error (1) "declaration of '{0}' overrides a 'final' function";
sema_ovl_ambiguous_call = Error (1) "call to '{0}' is ambiguous";
sema_ovl_ambiguous_conversion = Error (2) "conversion from {0} to {1} is ambiguous";
sema_ovl_ambiguous_conversion_in_cast = Error (3) "ambiguous conversion for {0:const_cast|static_cast|reinterpret_cast|dynamic_cast|C-style cast|functional-style cast} from {1} to {2}";
sema_ovl_ambiguous_ctor = Error (1) "call to constructor of {0} is ambiguous";
sema_ovl_ambiguous_member_call = Error (1) "call to member function '{0}' is ambiguous";
sema_ovl_ambiguous_object_call = Error (1) "call to object of type {0} is ambiguous";
sema_ovl_ambiguous_oper_binary = Error (3) "use of overloaded operator '{0}' is ambiguous (with operand types {1} and {2})";
sema_ovl_ambiguous_oper_unary = Error (2) "use of overloaded operator '{0}' is ambiguous (operand type {1})";
sema_ovl_ambiguous_reversed_operator = ExtWarn [AmbiguousReversedOperator] (4) "ISO C++20 considers use of overloaded operator '{0}' (with operand types {1} and {2}) to be ambiguous despite there being a unique best viable function{3: with non-reversed arguments|}";
sema_ovl_ambiguous_subscript_call = Error (1) "call to subscript operator of type {0} is ambiguous";
sema_ovl_deleted_comparison = Error (2) "object of type {0} cannot be compared because its {1} is implicitly deleted";
sema_ovl_deleted_conversion_in_cast = Error (3) "{0:const_cast|static_cast|reinterpret_cast|dynamic_cast|C-style cast|functional-style cast} from {1} to {2} uses deleted function";
sema_ovl_deleted_member_call = Error (2) "call to deleted member function '{0}'{1}";
sema_ovl_deleted_object_call = Error (2) "call to deleted function call operator in type {0}{1}";
sema_ovl_deleted_oper = Error (2) "overload resolution selected deleted operator '{0}'{1}";
sema_ovl_deleted_special_oper = Error (2) "object of type {0} cannot be {1:constructed|copied|moved|assigned|assigned|destroyed} because its {1:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} is implicitly deleted";
sema_ovl_diff_return_type = Error (0) "functions that differ only in their return type cannot be overloaded";
sema_ovl_no_conversion_in_cast = Error (3) "no matching conversion for {0:const_cast|static_cast|reinterpret_cast|dynamic_cast|C-style cast|functional-style cast} from {1} to {2}";
sema_ovl_no_viable_ctor = Error (1) "no matching constructor for initialization of {0}";
sema_ovl_no_viable_function_in_call = Error (1) "no matching function for call to '{0}'";
sema_ovl_no_viable_member_function_in_call = Error (1) "no matching member function for call to '{0}'";
sema_ovl_no_viable_object_call = Error (1) "no matching function for call to object of type {0}";
sema_ovl_no_viable_oper = Error (1) "no viable overloaded '{0}'";
sema_ovl_no_viable_subscript = Error (1) "no viable overloaded operator[] for type {0}";
sema_ovl_rewrite_equalequal_not_bool = Error (2) "return type {0} of selected 'operator==' function for rewritten '{1}' comparison is not 'bool'";
sema_ovl_rewrite_equalequal_not_bool_ext = ExtWarn [RewriteNotBool] (2) "ISO C++20 requires return type of selected 'operator==' function for rewritten '{1}' comparison to be 'bool', not {0}";
sema_ovl_static_nonstatic_member = Error (0) "static and non-static member functions with the same parameter types cannot be overloaded";
sema_ovl_unresolvable = Error (1) "reference to overloaded function could not be resolved; did you mean to call it{0:| with no arguments}?";
sema_ownership_integer_args = Error (1) "{0} attribute only applies to integer arguments";
sema_ownership_returns_pointer = Error (1) "{0} attribute only applies to functions that return a pointer";
sema_pack_expansion_member_init = Error (1) "pack expansion for initialization of member '{0}'";
sema_pack_expansion_without_packs = Error (0) "pack expansion does not contain any unexpanded parameter packs";
sema_pack_index_invalid = Error (3) "invalid index {0} for pack {1} of size {2}";
sema_pack_index_out_of_bounds = Error (0) "a parameter pack may not be accessed at an out of bounds index";
sema_pack_length_mismatch = Error (4) "pack expansion contains parameter packs '{0}' and '{1}' that have different lengths ({2} vs. {3})";
sema_pack_length_mismatch_outer = Error (3) "pack expansion contains parameter pack '{0}' that has a different length ({1} vs. {2}) from outer parameter packs";
sema_pack_length_mismatch_partial = Error (3) "pack expansion contains parameter pack '{0}' that has a different length (at least {1} vs. {2}) from outer parameter packs";
sema_pack_outside_template = Error (0) "pack declaration outside of template";
sema_param_constexpr_spec = Error (1) "function parameter cannot be {0:constexpr|consteval|constinit}";
sema_param_default_argument_nonfunc = Error (0) "default arguments can only be specified for parameters in a function declaration";
sema_param_default_argument_on_parameter_pack = Error (0) "parameter pack cannot have a default argument";
sema_param_default_argument_references_local = Error (1) "default argument references local variable '{0}' of enclosing function";
sema_param_default_argument_references_param = Error (1) "default argument references parameter '{0}'";
sema_param_default_argument_references_this = Error (0) "default argument references 'this'";
sema_param_pack_without_packs = Error (1) "type {0} of function parameter pack does not contain any unexpanded parameter packs";
sema_param_redefinition = Error (1) "redefinition of parameter '{0}'";
sema_param_with_void_type = Error (0) "argument may not have 'void' type";
sema_parameter_shadow_capture = Error (0) "a lambda parameter cannot shadow an explicitly captured entity";
sema_parameters_retval_fp16 = Error (1) "{0:parameters cannot|function return value cannot} have __fp16 type; did you forget * ?";
sema_parens_disambiguated_as_variable = Warning [VexingParse] (1) "parentheses were disambiguated as redundant parentheses around declaration of variable named '{0}'";
sema_partial_spec_ambiguous = Error (1) "ambiguous partial specializations of '{0}'";
sema_partial_spec_args_match_primary = Error (2) "{0:class|variable} template partial specialization does not specialize any template argument; to {1:declare|define} the primary template, remove the template argument list";
sema_partial_spec_friend = Error (0) "partial specialization cannot be declared as a friend";
sema_partial_spec_fully_specialized = Error (1) "partial specialization of '{0}' does not use any of its template parameters";
sema_partial_spec_not_deducible = WarningError [UnusablePartialSpecialization] (2) "{0:class|variable} template partial specialization contains {1:a template parameter|template parameters} that cannot be deduced; this partial specialization will never be used";
sema_partial_spec_not_more_specialized = WarningError [InvalidPartialSpecialization] (1) "{0:class|variable} template partial specialization is not more specialized than the primary template";
sema_partial_spec_redecl_scope = Error (2) "class template partial specialization of '{0}' not in a namespace enclosing '{1}'";
sema_passing_discards_qualifiers = ExtWarn [IncompatiblePointerTypesDiscardsQualifiers] (2) "passing {0} to parameter of type {1} discards qualifiers";
sema_placeholder_ambiguous = Error (1) "ambiguous reference to placeholder '{0}', which is defined multiple times";
sema_placeholder_constraints_not_satisfied = Error (2) "deduced type {0} does not satisfy {1}";
sema_placement_new_no_operator = Error (1) "no matching {0} function for non-allocating placement new expression; include <new>";
sema_placement_new_non_placement_delete = Error (0) "'new' expression with placement arguments refers to non-placement 'operator delete'";
// ----- WP-211 (GNU _Complex)
sema_plain_complex = Warning (0) "plain '_Complex' requires a type specifier; assuming '_Complex double'";
sema_pointer_to_reference = Error (2) "'{0}' declared as a pointer to a reference of type {1}";
sema_pragma_attr_attr_no_push = Error (0) "'#pragma clang attribute' attribute with no matching '#pragma clang attribute push'";
sema_pragma_attribute_invalid_matchers = Error (2) "attribute '{0}' can't be applied to {1}";
sema_pragma_attribute_matcher_negated_subrule_contradicts_subrule = Error (2) "negated attribute subject matcher sub-rule '{0}' contradicts sub-rule '{1}'";
sema_pragma_attribute_matcher_subrule_contradicts_rule = Error (2) "redundant attribute subject matcher sub-rule '{0}'; '{1}' already matches those declarations";
sema_pragma_attribute_no_pop_eof = Error (0) "unterminated '#pragma clang attribute push' at end of file";
sema_pragma_attribute_stack_mismatch = Error (1) "'#pragma clang attribute {0}pop' with no matching '#pragma clang attribute {0}push'";
sema_pragma_attribute_unused = Warning [PragmaClangAttribute] (1) "unused attribute '{0}' in '#pragma clang attribute push' region";
sema_pragma_loop_compatibility = Error (3) "{0:incompatible|duplicate} directives '{1}' and '{2}'";
sema_pragma_loop_invalid_argument_type = Error (1) "invalid argument of type {0}; expected an integer type";
sema_pragma_loop_precedes_nonloop = Error (1) "expected a for, while, or do-while loop to follow '{0}'";
sema_pragma_options_align_mac68k_unsupported = Error (0) "mac68k alignment pragma is not supported on this target";
sema_pragma_options_align_reset_failed = Warning [IgnoredPragmas] (1) "#pragma options align=reset failed: {0}";
sema_pragma_pack_invalid_alignment = Warning [IgnoredPragmas] (0) "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'";
sema_pragma_pack_no_pop_eof = Warning [PragmaPack] (0) "unterminated '#pragma pack (push, ...)' at end of file";
sema_pragma_pack_pop_identifier_and_alignment = Warning (0) "specifying both a name and alignment to 'pop' is undefined";
sema_pragma_pack_show = Warning (1) "value of #pragma pack(show) == {0}";
sema_pragma_pop_failed = Warning [IgnoredPragmas] (2) "#pragma {0}(pop, ...) failed: {1}";
sema_pragma_unused_not_var = Warning [IgnoredPragmas] (0) "only variables can be arguments to '#pragma unused'";
sema_pragma_unused_undeclared = Warning [IgnoredPragmas] (1) "undeclared variable {0} used as an argument for '#pragma unused'";
sema_predefined_identifier_outside_function = Warning [PredefinedIdentifierOutsideFunction] (0) "predefined identifier is only valid inside function";
sema_probability_not_constant_float = Error (0) "probability argument to __builtin_expect_with_probability must be constant floating-point expression";
sema_probability_out_of_range = Error (0) "probability argument to __builtin_expect_with_probability is outside the range [0.0, 1.0]";
sema_pseudo_dtor_base_not_scalar = Error (1) "object expression of non-scalar type {0} cannot be used in a pseudo-destructor expression";
sema_pseudo_dtor_call_with_args = Error (0) "call to pseudo-destructor cannot have any arguments";
sema_pseudo_dtor_not_called = Error (0) "reference to pseudo-destructor must be called; did you mean to call it with no arguments?";
sema_pseudo_dtor_not_type = Error (2) "'{0}' does not refer to a type name in pseudo-destructor expression; expected the name of type {1}";
sema_pseudo_dtor_type_mismatch = Error (2) "the type of object expression ({0}) does not match the type being destroyed ({1}) in pseudo-destructor expression";
sema_ptrmem_call_drops_quals = Error (3) "call to pointer to member function of type {0} drops '{1}' qualifier{2:|s}";
sema_ptrmem_const_ref_rvalue_compat = WarningOff [CxxPre20CompatPedantic] (0) "invoking a pointer to a 'const &' member function on an rvalue is incompatible with C++ standards before C++20";
sema_ptrmem_lhs_incompatible = Error (3) "left hand operand to {0} must be a {1:|pointer to }class compatible with the right hand operand, but is {2}";
sema_ptrmem_reference_member = Error (2) "cannot form a pointer-to-member to member '{0}' of reference type {1}";
sema_ptrmem_rhs_not_member_pointer = Error (2) "right hand operand to {0} has non-pointer-to-member type {1}";
sema_ptrmem_value_classify = Error (2) "pointer-to-member function type {0} can only be called on an {1:rvalue|lvalue}";
sema_pure_friend = Error (0) "friend declaration cannot have a pure-specifier";
sema_pure_not_virtual = Error (1) "'{0}' is not virtual and cannot be declared pure";
sema_pure_virtual_call_in_cdtor = Warning [CallToPureVirtualFromCtorDtor] (3) "call to pure virtual member function {0} has undefined behavior; overrides of {0} in subclasses are not available in the {1:constructor|destructor} of {2}";
sema_qualified_ctor_name_as_template = Error (1) "qualified reference to {0} is a constructor name rather than a template name in this context";
sema_qualified_ctor_name_as_type = Error (1) "qualified reference to {0} is a constructor name rather than a type in this context";
sema_qualified_ctor_name_despite_keyword = ExtWarn [InjectedClassName] (3) "ISO C++ specifies that qualified reference to '{0}' is a constructor name rather than a {1:template name|type} in this context, despite preceding '{2:typename|template}' keyword";
sema_qualified_fn_type = Error (3) "{0:non-member function|static member function} of type {1} cannot have '{2}' qualifier";
sema_qualified_friend_def = Error (1) "friend function definition cannot be qualified with '{0}'";
sema_qualified_member_of_unrelated = Error (2) "{0} is not a member of class {1}";
sema_qualified_param_declarator = Error (0) "parameter declarator cannot be qualified";
// WP-1471: clang err_qualified_typedef_declarator ([dcl.meaning.general]/2).
sema_qualified_typedef_declarator = Error (0) "typedef declarator cannot be qualified";
sema_range_on_array_parameter = Error (3) "cannot build range expression with array function parameter '{0}' since parameter with array type {1} is treated as pointer type {2}";
sema_read_only_not_assignable = Error (0) "read-only variable is not assignable";
sema_realimag_invalid_type = Error (2) "invalid type {0} to {1} operator";
sema_redeclaration_different_type = Error (3) "redeclaration of '{0}' with a different type: {1} vs {2}";
sema_redefine_extname_not_applied = Warning [Pragmas] (2) "#pragma redefine_extname is applicable to external C declarations only; not applied to {0:function|variable} '{1}'";
sema_redefinition = Error (1) "redefinition of '{0}'";
sema_redefinition_different_concept = Error (1) "redefinition of concept '{0}' with different template parameters or requirements";
sema_redefinition_different_kind = Error (1) "redefinition of '{0}' as different kind of symbol";
sema_redefinition_different_namespace_alias = Error (1) "redefinition of '{0}' as an alias for a different namespace";
sema_redefinition_different_type = Error (3) "redefinition of '{0}' with a different type: {1} vs {2}";
sema_redefinition_different_typedef = Error (3) "{0:typedef|type alias|type alias template} redefinition with different types ({1} vs {2})";
// WP-1550: clang `err_redefinition_extern_inline` (a GNU dialect only).
sema_redefinition_extern_inline = Error (2) "redefinition of a 'extern inline' function '{0}' is not supported in {1:C99 mode|C++}";
sema_redefinition_of_enumerator = Error (1) "redefinition of enumerator '{0}'";
sema_redefinition_of_label = Error (1) "redefinition of label '{0}'";
sema_redundant_constexpr_static_def = WarningOff [DeprecatedRedundantConstexprStaticDef] (0) "out-of-line definition of constexpr static data member is redundant in C++17 and is deprecated";
sema_redundant_parens_around_declarator = WarningOff [RedundantParens] (0) "redundant parentheses surrounding declarator";
sema_ref_capture_with_ref_default = Error (0) "'&' cannot precede a capture when the capture default is '&'";
sema_ref_init_ambiguous = Error (2) "reference initialization of type {0} with initializer of type {1} is ambiguous";
sema_ref_non_value = Error (1) "{0} does not refer to a value";
sema_ref_qualifier_overload = Error (2) "cannot overload a member function {0:without a ref-qualifier|with ref-qualifier '&'|with ref-qualifier '&&'} with a member function {1:without a ref-qualifier|with ref-qualifier '&'|with ref-qualifier '&&'}";
sema_ref_uninit_use = Warning [Uninitialized] (1) "reference {0} is not yet bound to a value when used here";
sema_refconst_no_ctor = Warning (2) "{0:struct|interface|union|class|enum} {1} does not declare any constructor to initialize its non-modifiable members";
sema_reference_bind_drops_quals = Error (4) "binding reference of type {0} to value of type {1} drops {2} qualifier{3:|s}";
sema_reference_bind_failed = Error (4) "reference to {1:type|incomplete type} {0} could not bind to an {2:rvalue|lvalue} of type {3}";
sema_reference_bind_incompatible_quals = Error (2) "binding reference of type {0} to value of type {1} not permitted due to incompatible qualifiers";
sema_reference_bind_to_bitfield = Error (2) "{0:non-const|volatile} reference cannot bind to bit-field{1}";
sema_reference_bind_to_init_list = Error (1) "reference to type {0} cannot bind to an initializer list";
sema_reference_bind_to_vector_element = Error (1) "{0:non-const|volatile} reference cannot bind to vector element";
sema_reference_has_multiple_inits = Error (0) "reference cannot be initialized with multiple values";
sema_reference_to_local_in_enclosing = Error (2) "reference to local variable '{0}' declared in enclosing {1}";
sema_reference_to_reference = Error (1) "'{0}' declared as a reference to a reference";
sema_reference_to_unsatisfied_function = Error (1) "invalid reference to function {0}: constraints not satisfied";
sema_reference_to_void = Error (0) "cannot form a reference to 'void'";
sema_reference_var_requires_init = Error (1) "declaration of reference variable '{0}' requires an initializer";
sema_reference_without_init = Error (1) "reference to type {0} requires an initializer";
// [expr.reflect]/7.1.1 (WP-781)
sema_reflect_init_capture = Error (0) "cannot take the reflection of a local entity declared by init-capture";
// [expr.reflect]/7.1.4 (WP-781)
sema_reflect_intervening_lambda = Error (0) "cannot take the reflection of a local entity for which there is an intervening lambda expression";
sema_reflect_nttp = Error (1) "'^^' cannot be applied to a non-type template parameter '{0}'";
sema_reflect_operand = Error (0) "'^^' cannot be applied to this operand";
sema_reflect_overload_set = Error (0) "cannot take the reflection of an overload set";
// [expr.reflect]/7: a local parameter of a requires-expression (WP-1524)
sema_reflect_requires_param = Error (1) "'^^' cannot be applied to a local parameter of a requires-expression '{0}'";
// [expr.reflect]/5: lookup found a declaration that replaced a
// using-declarator (WP-1505)
sema_reflect_using_declarator = Error (1) "cannot take the reflection of '{0}', which names a declaration introduced by a using-declaration";
sema_register_storage_class = WarningError [Register] (0) "ISO C++17 does not allow 'register' storage class specifier";
// clang `err_attribute_regparm_invalid_number` (WP-808)
sema_regparm_invalid_number = Error (1) "'regparm' parameter must be between 0 and {0} inclusive";
// clang `err_attributes_regparm_mismatch`; {1} is
// `without the regparm` or `with the regparm(N)` (WP-808)
sema_regparm_mismatch = Error (2) "function declared with regparm({0}) attribute was previously declared {1} attribute";
// clang `err_attribute_regparm_wrong_platform` (WP-808)
sema_regparm_wrong_platform = Error (0) "'regparm' is not valid on this platform";
sema_reinterpret_cast_small_int = Error (1) "cast from pointer to smaller type {0} loses information";
sema_reorder_ctor = WarningOff [ReorderCtor] (4) "{0:field|base class} {1} will be initialized after {2:field|base} {3}";
sema_reorder_ctor_multiple = WarningOff [ReorderCtor] (0) "initializer order does not match the declaration order";
sema_require_const_init_added_too_late = Warning [IgnoredAttributes] (0) "'require_constant_initialization' attribute added after initialization of variable";
sema_requires_positive_value = Error (2) "{1:invalid value '{0}'; must be positive|value '{0}' is too large}";
sema_ret_addr_label = Warning [ReturnStackAddress] (0) "returning address of label, which is local";
// WP-204: clang's `checkExprLifetime` for a return ([stmt.return],
// spec/sema-class.md §5.6).
sema_ret_stack_addr = Warning [ReturnStackAddress] (3) "{0:address of|reference to} stack memory associated with {1:local variable|parameter} {2} returned";
sema_return_has_expr = Error (1) "void function '{0}' should not return a value";
sema_return_in_coroutine = Error (0) "return statement not allowed in coroutine; did you mean 'co_return'?";
sema_return_in_ctor_handler = Error (0) "return in the catch of a function try block of a constructor is illegal";
sema_return_init_list = Error (1) "void function '{0}' must not return a value";
sema_return_local_temp_addr = Warning [ReturnStackAddress] (0) "returning address of local temporary object";
sema_return_local_temp_ref = Warning [ReturnStackAddress] (0) "returning reference to local temporary object";
sema_return_missing_expr = Error (1) "non-void function '{0}' should return a value";
sema_riscv_rvv_vector_bits_unsupported = Error (0) "'riscv_rvv_vector_bits' attribute is not supported on targets missing 'zve32x'; specify an appropriate -march= or -mcpu=";
sema_rotation_argument_to_cadd = Error (0) "argument should be the value 90 or 270";
sema_rotation_argument_to_cmla = Error (0) "argument should be the value 0, 90, 180 or 270";
sema_rref_in_exception_spec = Error (1) "rvalue reference type {0} is not allowed in exception specification";
sema_rvalue_ref_bind_to_lvalue = Error (2) "rvalue reference to type {0} cannot bind to lvalue of type {1}";

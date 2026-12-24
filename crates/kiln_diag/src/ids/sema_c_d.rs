// Diagnostic ids `sema_c*` to `sema_d*` (spec/diag.md §2.4).
// One row per line, sorted by name; a comment directly above a row
// belongs to it. `cargo xtask diag-split` maintains this layout.

sema_c99_flexible_array_member = Extension [C99Extensions] (0) "flexible array members are a C99 feature";
sema_c_addrof_void = Extension (0) "ISO C forbids taking the address of an expression of type 'void'";
// WP-1276: C assignment constraints (clang `DiagnoseAssignmentResult`; {2} is the action).
sema_c_assign_discards_nested_qualifiers = ExtWarn [IncompatiblePointerTypesDiscardsQualifiers] (3) "{2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}} discards qualifiers in nested pointer types";
sema_c_assign_discards_qualifiers = ExtWarn [IncompatiblePointerTypesDiscardsQualifiers] (3) "{2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}} discards qualifiers";
sema_c_assign_incompatible = Error (4) "{2:assigning to {0} from incompatible type {1}|passing {0} to parameter of incompatible type {1}|returning {0} from a function with incompatible result type {1}|converting {0} to incompatible type {1}|initializing {0} with an expression of incompatible type {1}}{3:|; dereference with *|; take the address with &|; remove *|; remove &}";
sema_c_assign_incompatible_function_pointer = WarningError [IncompatibleFunctionPointerTypes] (4) "incompatible function pointer types {2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}}{3:|; dereference with *|; take the address with &|; remove *|; remove &}";
sema_c_assign_incompatible_pointer = ExtWarn [IncompatiblePointerTypes] (4) "incompatible pointer types {2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}}{3:|; dereference with *|; take the address with &|; remove *|; remove &}";
// clang 22 makes `-Wincompatible-pointer-types` an error by default in C
// (clang 19 warns); emitted at -fclang-compat=22 in place of
// `sema_c_assign_incompatible_pointer` (WP-1285)
sema_c_assign_incompatible_pointer_default_error = WarningError [IncompatiblePointerTypes] (4) "incompatible pointer types {2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}}{3:|; dereference with *|; take the address with &|; remove *|; remove &}";
sema_c_assign_int_to_pointer = WarningError [IntConversion] (4) "incompatible integer to pointer conversion {2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}}{3:|; dereference with *|; take the address with &|; remove *|; remove &}";
sema_c_assign_pointer_sign = ExtWarn [PointerSign] (4) "{2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}} converts between pointers to integer types {3:with different sign|where one is of the unique plain 'char' type and the other is not}";
sema_c_assign_pointer_to_int = WarningError [IntConversion] (4) "incompatible pointer to integer conversion {2:assigning to {0} from {1}|passing {0} to parameter of type {1}|returning {0} from a function with result type {1}|converting {0} to type {1}|initializing {0} with an expression of type {1}}{3:|; dereference with *|; take the address with &|; remove *|; remove &}";
// WP-1550: clang `warn_builtin_unknown` (`ImplicitlyDefineFunction`).
sema_c_builtin_unknown = WarningError [ImplicitFunctionDeclaration] (1) "use of unknown builtin '{0}'";
// WP-1276: C functions without a prototype (clang `warn_strict_uses_without_prototype`, `warn_non_prototype_changes_behavior`, `note_conflicting_prototype`).
sema_c_call_without_prototype = Warning [DeprecatedNonPrototype] (2) "passing arguments to {0:a function|'{1}'} without a prototype is deprecated in all versions of C and is not supported in C23";
sema_c_cast_non_int_to_pointer = Error (1) "operand of type {0} cannot be cast to a pointer type";
// C 6.5.4p2: a cast names a scalar type; a structure or union cast to
// its own type is an extension (clang `ext_typecheck_cast_nonscalar`).
sema_c_cast_nonscalar_same = Extension (1) "C99 forbids casting nonscalar type {0} to the same type";
// C 6.5.4p4: a pointer and a floating type do not convert by a cast
sema_c_cast_pointer_to_non_int = Error (1) "pointer cannot be cast to type {0}";
// GNU cast to union (WP-1587): `(union U)x` where `x` has a member's
// type (clang `ext_typecheck_cast_to_union`,
// `err_typecheck_cast_to_union_no_type`).
sema_c_cast_to_union = Extension [GnuUnionCast] (0) "cast to union type is a GNU extension";
sema_c_cast_to_union_no_type = Error (1) "cast to union type from type {0} not present in union";
sema_c_compare_complete_incomplete_pointers = Extension [C11Extensions] (4) "pointer comparisons before C11 need to be between two complete or two incomplete types; {0} is {2:|in}complete and {1} is {3:|in}complete";
// C 6.5.8/6.5.9 constraint violations that clang (and GCC) accept with a
// warning in C (WP-1285)
sema_c_comparison_distinct_pointers = ExtWarn [CompareDistinctPointerTypes] (2) "comparison of distinct pointer types ({0} and {1})";
sema_c_comparison_fptr_to_void = Extension (2) "equality comparison between function pointer and void pointer ({0} and {1})";
sema_c_comparison_pointer_integer = ExtWarn [PointerIntegerCompare] (2) "comparison between pointer and integer ({0} and {1})";
sema_c_cond_incompatible_pointers = ExtWarn [PointerTypeMismatch] (2) "pointer type mismatch ({0} and {1})";
// C 6.5.15 `?:` operands clang accepts as GNU extensions (WP-1285)
sema_c_cond_one_void = Extension (0) "C99 forbids conditional expressions with only one void side";
sema_c_cond_pointer_integer_mismatch = ExtWarn [ConditionalTypeMismatch] (2) "pointer/integer type mismatch in conditional expression ({0} and {1})";
sema_c_conflicting_prototype_note = Note (0) "conflicting prototype is here";
sema_c_forward_ref_enum = Extension (0) "ISO C forbids forward references to 'enum' types";
sema_c_ident_list_in_fn_declaration = Error (0) "a parameter list without types is only allowed in a function definition";
sema_c_implicit_function_decl = WarningOff [ImplicitFunctionDeclaration] (1) "implicit declaration of function '{0}'";
sema_c_implicit_function_decl_c99 = WarningError [ImplicitFunctionDeclaration] (1) "call to undeclared function '{0}'; ISO C99 and later do not support implicit function declarations";
sema_c_implicit_int = WarningOff [ImplicitInt] (0) "type specifier missing, defaults to 'int'";
sema_c_implicit_int_c99 = WarningError [ImplicitInt] (0) "type specifier missing, defaults to 'int'; ISO C99 and later do not support implicit int";
// clang `checkIntToPointerCast` (C-style casts of a non-constant integer)
sema_c_int_to_pointer_cast = Warning [IntToPointerCast] (2) "cast to {1} from smaller integer type {0}";
sema_c_int_to_void_pointer_cast = Warning [IntToVoidPointerCast] (2) "cast to {1} from smaller integer type {0}";
sema_c_knr_param_missing = Error (1) "parameter named '{0}' is missing";
sema_c_knr_param_not_declared = WarningError [ImplicitInt] (1) "parameter '{0}' was not declared, defaults to 'int'; ISO C99 and later do not support implicit int";
sema_c_knr_wrong_arg_count = Warning (2) "too {0:few|many} arguments in call to '{1}'";
sema_c_non_literal_null = Warning [NonLiteralNullConversion] (1) "expression which evaluates to zero treated as a null pointer constant of type {0}";
sema_c_non_prototype_conflict = Warning [DeprecatedNonPrototype] (2) "a function declaration without a prototype is deprecated in all versions of C and is treated as a zero-parameter prototype in C23, conflicting with a {0:previous|subsequent} {1:declaration|definition}";
sema_c_non_prototype_definition = Warning [DeprecatedNonPrototype] (0) "a function definition without a prototype is deprecated in all versions of C and is not supported in C23";
sema_c_non_prototype_unsupported = Warning [DeprecatedNonPrototype] (0) "a function declaration without a prototype is deprecated in all versions of C and is not supported in C23";
sema_c_ordered_comparison_function_pointers = ExtWarn [OrderedCompareFunctionPointers] (2) "ordered comparison of function pointers ({0} and {1})";
sema_c_ordered_comparison_pointer_integer = Warning (2) "ordered comparison between pointer and integer ({0} and {1})";
sema_c_ordered_comparison_pointer_zero = Extension (2) "ordered comparison between pointer and zero ({0} and {1}) is an extension";
sema_c_pointer_to_enum_cast = Warning [PointerToEnumCast] (2) "cast to smaller integer type {1} from {0}";
// C 6.3.2.3p6 (WP-1285): a pointer converted to a narrower integer is
// implementation-defined in C, not an error (clang `CheckCStyleCast`)
sema_c_pointer_to_int_cast = Warning [PointerToIntCast] (2) "cast to smaller integer type {1} from {0}";
sema_c_strict_prototypes = Extension [StrictPrototypes] (0) "a function declaration without a prototype is deprecated in all versions of C";
// GNU `void *` subscript (C mode, WP-1285)
sema_c_subscript_void_pointer = Extension [GnuPointerArith] (0) "subscript of a pointer to void is a GNU extension";
sema_c_tag_without_keyword = Error (2) "must use '{0}' tag to refer to type '{1}'";
sema_c_type_defined_in_offsetof = Extension [C23Extensions] (1) "defining a type within '{0:__builtin_offsetof|offsetof}' is a C23 extension";
sema_c_void_pointer_to_enum_cast = Warning [VoidPointerToEnumCast] (2) "cast to smaller integer type {1} from {0}";
sema_c_void_pointer_to_int_cast = Warning [VoidPointerToIntCast] (2) "cast to smaller integer type {1} from {0}";
// C 6.5.3.2p4 (WP-1285): `*p` of a `void *` is a `void` expression in C
sema_c_void_ptr_dereference = ExtWarn [VoidPtrDereference] (1) "ISO C does not allow indirection on operand of type {0}";
sema_call_deleted_ctor = Error (2) "call to deleted constructor of {0}{1}";
sema_call_deleted_function = Error (2) "call to deleted function {0}{1}";
sema_call_different_arg_types = Error (2) "arguments are of different types ({0} vs {1})";
sema_call_function_incomplete_return = Error (1) "calling function with incomplete return type {0}";
sema_call_implicitly_deleted_ctor = Error (2) "call to implicitly-deleted {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} of {1}";
sema_call_incomplete_return = Error (2) "calling {0} with incomplete return type {1}";
sema_call_not_function = Error (1) "called object type {0} is not a function or function pointer";
sema_call_requires_real_fp = Error (1) "argument type {0} is not a real floating point type";
sema_call_too_few_args = Error (2) "too few arguments to function call, expected {0}, have {1}";
sema_call_too_few_args_at_least = Error (2) "too few arguments to function call, expected at least {0}, have {1}";
sema_call_too_few_args_one = Error (1) "too few arguments to function call, single argument '{0}' was not specified";
sema_call_too_many_args = Error (2) "too many arguments to function call, expected {0}, have {1}";
sema_call_too_many_args_at_most = Error (2) "too many arguments to function call, expected at most {0}, have {1}";
sema_call_too_many_args_one = Error (2) "too many arguments to function call, expected single argument '{0}', have {1} arguments";
sema_callback_argument_unknown = Error (1) "'callback' attribute argument '{0}' is not a known function parameter";
sema_callback_callee_is_variadic = Error (0) "'callback' attribute callee may not be variadic";
sema_callback_callee_no_function_type = Error (0) "'callback' attribute callee does not have function type";
sema_callback_callee_parameter_count = Error (6) "{0} attribute references function of type {1} which expects {2} argument{3:|s} but attribute specifies {4} parameter index argument{5:|s}";
sema_callback_implicit_this_unavailable = Error (1) "'callback' argument at position {0} references unavailable implicit 'this'";
sema_callback_invalid_callee = Error (0) "'callback' attribute specifies invalid callback callee";
sema_callback_no_callee = Error (0) "'callback' attribute specifies no callback callee";
sema_cannot_pass_to_vararg = Error (2) "cannot pass expression of type {0} to variadic {1:function|block|method|constructor}";
sema_cannot_use_trivial_abi = Warning [IgnoredAttributes] (1) "'trivial_abi' cannot be applied to {0}";
sema_capture_class_member = Error (1) "class member '{0}' cannot appear in capture list as it is not a variable";
sema_capture_more_than_once = Error (1) "'{0}' can appear only once in a capture list";
sema_capture_not_automatic = Error (1) "'{0}' cannot be captured because it does not have automatic storage duration";
sema_capture_not_variable = Error (1) "'{0}' in capture list does not name a variable";
sema_capture_of_abstract_type = Error (1) "by-copy capture of value of abstract type {0}";
sema_capture_of_incomplete_or_sizeless_type = Error (3) "by-copy capture of variable {0} with {1:incomplete|sizeless} type {2}";
sema_carries_dependency_missing_on_first_decl = Error (1) "{0:function|parameter} declared '[[carries_dependency]]' after its first declaration";
// WP-954: [dcl.attr.depend]: clang `err_carries_dependency_param_not_function_decl`,
// `err_carries_dependency_missing_on_first_decl`,
// `note_carries_dependency_missing_first_decl`.
sema_carries_dependency_param_not_function_decl = Error (0) "'[[carries_dependency]]' attribute only allowed on parameter in a function declaration or lambda";
sema_case_empty_range = Warning (0) "empty case range specified";
sema_case_not_in_switch = Error (0) "'case' statement not in switch statement";
sema_case_value_overflow = Warning [Switch] (2) "overflow converting case value to switch condition type ({0} to {1})";
sema_cast_nonnull_to_bool = Warning [PointerBoolConversion] (2) "nonnull {0:function call|parameter} '{1}' will evaluate to 'true' on first encounter";
sema_cast_to_incomplete = Error (1) "cast to incomplete type {0}";
sema_catch_incomplete = Error (1) "cannot catch incomplete type {0}";
sema_catch_incomplete_ptr = Error (1) "cannot catch pointer to incomplete type {0}";
sema_catch_incomplete_ref = Error (1) "cannot catch reference to incomplete type {0}";
sema_catch_rvalue_ref = Error (0) "cannot catch exceptions by rvalue reference";
// clang `err_catch_variably_modified` (WP-1739).
sema_catch_variably_modified = Error (1) "cannot catch variably modified type {0}";
sema_caught_by_earlier_handler = Warning [Exceptions] (1) "exception of type {0} will be caught by earlier handler";
sema_cce_conversion_not_allowed = Error (2) "conversion from {0} to {1} is not allowed in a converted constant expression";
sema_cce_narrowing_value = WarningError [Cxx11Narrowing] (3) "{0} evaluates to {1}, which cannot be narrowed to type {2}";
sema_cce_not_implicitly_convertible = Error (2) "value of type {0} is not implicitly convertible to {1}";
sema_cce_ref_binds_bitfield = Error (0) "reference cannot bind to bit-field in converted constant expression";
sema_cce_ref_binds_temporary = Error (2) "conversion from {0} to {1} in converted constant expression would bind reference to a temporary";
// clang `err_cconv_change` / `warn_cconv_unsupported` (WP-808)
sema_cconv_change = Error (2) "function declared '{0}' here was previously declared {1}";
sema_cconv_incompatible = Error (2) "{0} and {1} attributes are not compatible";
sema_cconv_unsupported = Warning [IgnoredAttributes] (1) "'{0}' calling convention is not supported for this target";
// clang `err_cconv_varargs` (`supportsVariadicCall`; WP-1745)
sema_cconv_varargs = Error (1) "variadic function cannot use {0} calling convention";
sema_cdtor_function_try_handler_mem_expr = Warning [Exceptions] (1) "cannot refer to a non-static member from the handler of a {0:constructor|destructor} function try block";
sema_choose_expr_requires_constant = Error (0) "'__builtin_choose_expr' requires a constant expression";
sema_circular_arrow = Error (0) "circular pointer delegation detected";
// WP-1471: clang err_class_redeclared_with_different_access ([class.access.spec]/4).
sema_class_redeclared_with_different_access = Error (2) "'{0}' redeclared with '{1:public|protected|private}' access";
sema_class_spec_not_in_enclosing_ns = Error (2) "class template specialization of '{0}' not in a namespace enclosing '{1}'";
sema_cleanup_arg_named_not_function = Error (1) "'cleanup' argument {0} is not a function";
sema_cleanup_arg_not_function = Error (0) "'cleanup' argument is not a function";
sema_cleanup_arg_not_single_function = Error (1) "'cleanup' argument {0} is not a single function";
sema_cleanup_ext = Warning [GccCompat] (0) "GCC does not allow the 'cleanup' attribute argument to be anything other than a simple identifier";
sema_cleanup_func_arg_incompatible_type = Error (3) "'cleanup' function {0} parameter has type {1} which is incompatible with type {2}";
sema_cleanup_func_must_take_one_arg = Error (1) "'cleanup' function {0} must take 1 parameter";
sema_cmp_category_not_found = Error (2) "cannot {1:use builtin operator '<=>'|default 'operator<=>'} because type '{0}' was not found; include <compare>";
sema_compare_enum_enum_deprecated = Warning [DeprecatedEnumCompare] (3) "{0:arithmetic between|bitwise operation between|comparison of|conditional expression between|compound assignment to} different enumeration types ({1} and {2}) is deprecated";
sema_comparison_always = Warning [TautologicalCompare] (2) "{0:self-|array }comparison always evaluates to {1:a constant|true|false|'std::strong_ordering::equal'}";
sema_comparison_distinct_pointers = Error (2) "comparison of distinct pointer types ({0} and {1})";
sema_comparison_pointer_integer = Error (2) "comparison between pointer and integer ({0} and {1})";
sema_complex_to_real_cxx = Error (2) "implicit conversion from {0} to {1} is not permitted in C++";
sema_compound_qualified_function_type = Error (4) "{0:pointer|reference} to function type {1:|{2} }cannot have '{3}' qualifier";
// ----- WP-1734 (clang `err_concept_decls_may_only_appear_in_global_namespace_scope`; [temp.concept])
sema_concept_decls_namespace_scope_only = Error (0) "concept declarations may only appear in global or namespace scope";
sema_concept_self_reference = Error (0) "a concept definition cannot refer to itself";
sema_concept_template_param_constraints = Error (0) "concept template parameter cannot have associated constraints";
sema_conditional_ambiguous = Error (2) "conditional expression is ambiguous; {0} can be converted to {1} and vice versa";
sema_conditional_ambiguous_ovl = Error (2) "conditional expression is ambiguous; {0} and {1} can be converted to several common types";
sema_conditional_enum_enum_deprecated = Warning [DeprecatedEnumCompareConditional] (3) "{0:arithmetic between|bitwise operation between|comparison of|conditional expression between|compound assignment to} different enumeration types ({1} and {2}) is deprecated";
sema_conditional_vector_cond_result_mismatch = Error (0) "cannot mix vectors and extended vectors in a vector conditional";
sema_conditional_vector_element_size = Error (2) "vector condition type {0} and result type {1} do not have elements of the same size";
sema_conditional_vector_has_void = Error (1) "GNU vector conditional operand cannot be {0:void|a throw expression}";
// the stray `}` is clang 19's (a `%diff` typo in the .td file).
sema_conditional_vector_mismatched = Error (2) "vector operands to the vector conditional must be the same type ({0} and {1})}}";
sema_conditional_vector_operand_type = Error (1) "enumeration type {0} is not allowed in a vector conditional";
sema_conditional_vector_scalar_type_unsupported = Error (2) "scalar type {0} not supported with vector condition type {1}";
sema_conditional_vector_size = Error (2) "vector condition type {0} and result type {1} do not have the same number of elements";
sema_conditional_void_nonvoid = Error (2) "{0:left|right} operand to ? is void, but {0:right|left} operand is of type {1}";
sema_conflicting_overriding_attributes = Error (3) "virtual function '{0}' has different attributes ({1}) than the function it overrides (which has {2})";
// clang `err_conflicting_overriding_cc_attributes` (WP-808)
sema_conflicting_overriding_cc = Error (3) "virtual function '{0}' has different calling convention attributes ({1}) than the function it overrides (which has calling convention {2})";
sema_conflicting_types = Error (1) "conflicting types for '{0}'";
sema_const_attr_with_pure = Warning [IgnoredAttributes] (0) "'const' attribute imposes more restrictions; 'pure' attribute ignored";
sema_const_member_assign = Error (1) "cannot assign to non-static data member within const member function '{0}'";
sema_const_pure_void_return = Warning [IgnoredAttributes] (1) "'{0}' attribute on function returning 'void'; attribute ignored";
sema_constant_conversion = Warning [ConstantConversion] (4) "implicit conversion from {0} to {1} changes value from {2} to {3}";
sema_constant_integer_arg_type = Error (1) "argument to '{0}' must be a constant integer";
sema_constant_logical_operand = Warning [ConstantLogicalOperand] (1) "use of logical '{0}' with constant operand";
sema_consteval_block_non_constant = Error (0) "consteval block is not a constant expression";
sema_consteval_dtor = Error (0) "destructor cannot be declared consteval";
// [expr.const.imm]/2.1, /3 (P4101R1): an immediate constant expression (a consteval-only value) outside an immediate function context and an immediate-escalating function; also [expr.const.const]/3's odr-use of a variable later defined as an immediate object.
sema_consteval_only_expr = Error (0) "consteval-only value outside an immediate function context";
// kiln restriction until a run-time std::meta::info exists (WP-1328 land 2; P2996R13 [basic.types.general]/12's function rule, removed by P4101R1).
// [expr.const.const]/3 (P4101R1): an immediate object that is not a constexpr variable's (a non-constexpr variable initialized with a consteval-only value).
sema_consteval_only_var = Error (1) "'{0}' is initialized with a consteval-only value but is not declared 'constexpr'";
sema_consteval_overrides = Error (2) "{0:consteval|non-consteval} function '{1}' cannot override a {0:non-consteval|consteval} function";
sema_consteval_wrong_decl_kind = Error (0) "consteval can only be used in function declarations";
sema_constexpr_body_invalid_stmt = Error (2) "statement not allowed in {1:constexpr|consteval} {0:function|constructor}";
sema_constexpr_body_invalid_stmt_cxx20 = ExtWarn [Cxx20Extensions] (1) "use of this statement in a constexpr {0:function|constructor} is a C++20 extension";
sema_constexpr_body_invalid_stmt_cxx23 = ExtWarn [Cxx23Extensions] (1) "use of this statement in a constexpr {0:function|constructor} is a C++23 extension";
sema_constexpr_body_no_return = Error (1) "no return statement in {0:constexpr|consteval} function";
// WP-1685: clang ext_constexpr_ctor_missing_init ([dcl.constexpr]/4 before C++20, P1331R2).
sema_constexpr_ctor_missing_init = ExtWarn [Cxx20Extensions] (0) "constexpr constructor that does not initialize all members is a C++20 extension";
sema_constexpr_dtor = Error (0) "destructor cannot be declared constexpr";
sema_constexpr_function_try_block_cxx20 = ExtWarn [Cxx20Extensions] (1) "function try block in constexpr {0:function|constructor} is a C++20 extension";
sema_constexpr_invalid_template_arg = Error (3) "{0} to {1}{2} is not allowed in a template argument";
// WP-1677: clang ext_constexpr_local_var_no_init ([dcl.constexpr]/3 before C++20, P1331R2).
sema_constexpr_local_var_no_init = ExtWarn [Cxx20Extensions] (1) "uninitialized variable in a constexpr {0:function|constructor} is a C++20 extension";
sema_constexpr_local_var_non_literal = Error (2) "variable of non-literal type {1} cannot be defined in a constexpr {0:function|constructor} before C++23";
sema_constexpr_main = Error (1) "'main' is not allowed to be declared {0:constexpr|consteval}";
sema_constexpr_never_constant = WarningError [InvalidConstexpr] (2) "{1:constexpr|consteval} {0:function|constructor} never produces a constant expression";
sema_constexpr_non_literal = Error (0) "constexpr can only be used in variable and function declarations";
sema_constexpr_non_literal_param = Error (4) "{0:constexpr|consteval} {1:function|constructor}'s {2} parameter type {3} is not a literal type";
sema_constexpr_non_literal_return = Error (2) "{0:constexpr|consteval} function's return type {1} is not a literal type";
sema_constexpr_nonstatic_member = Error (0) "non-static data member cannot be constexpr; did you intend to make it static?";
// ----- WP-1500 (clang `warn_cxx14_compat_constexpr_not_const`)
sema_constexpr_not_const = Warning [ConstexprNotConst] (0) "'constexpr' non-static member function will not be implicitly 'const' in C++14; add 'const' to avoid a change in behavior";
sema_constexpr_redecl_mismatch = Error (3) "{0:non-constexpr|constexpr|consteval} declaration of '{1}' follows {2:non-constexpr|constexpr|consteval} declaration";
// WP-1630: clang ext_constexpr_static_var ([dcl.constexpr]/3 before C++23).
sema_constexpr_static_var = ExtWarn [Cxx23Extensions] (2) "definition of a {1:static|thread_local} variable in a constexpr {0:function|constructor} is a C++23 extension";
sema_constexpr_tag = Error (2) "{0:class|struct|interface|union|enum|enum class|enum struct} cannot be marked {1:constexpr|consteval|constinit}";
// WP-1685: clang ext_constexpr_union_ctor_no_init ([dcl.constexpr]/4 before C++20, P1331R2).
sema_constexpr_union_ctor_no_init = ExtWarn [Cxx20Extensions] (0) "constexpr union constructor that does not initialize any member is a C++20 extension";
// [dcl.constexpr]/1: a constexpr variable declaration shall be a definition (clang err_invalid_constexpr_var_decl).
sema_constexpr_var_decl_not_definition = Error (0) "constexpr variable declaration must be a definition";
sema_constexpr_var_non_constant = Error (1) "constexpr variable '{0}' must be initialized by a constant expression";
sema_constexpr_var_non_literal = Error (1) "constexpr variable cannot have non-literal type {0}";
sema_constexpr_var_requires_const_destruction = Error (1) "constexpr variable '{0}' must have constant destruction";
// [basic.link]/15.2, /17: a constexpr variable of a module interface initialized to a TU-local value is an exposure (GCC 16.1 rejects; clang 22 has no diagnostic; WP-1669).
sema_constexpr_var_tu_local_value = Error (2) "constexpr variable '{0}' is initialized to a TU-local value: it exposes TU-local entity '{1}'";
sema_constexpr_virtual_base = Error (3) "constexpr {0:member function|constructor} not allowed in {1:struct|interface|class} with virtual base {2:class|classes}";
// WP-1834: clang `err_constinit_added_too_late`, `note_constinit_missing_here` (specifier form).
sema_constinit_added_too_late = Error (0) "'constinit' specifier added after initialization of variable";
sema_constinit_local = Error (0) "local variable cannot be declared 'constinit'";
sema_constinit_non_constant = Error (0) "variable does not have a constant initializer";
// [dcl.constinit]/1: clang `err_constinit_non_variable` (WP-3732).
sema_constinit_non_var = Error (0) "constinit can only be used in variable declarations";
sema_constraint_depends_on_self = Error (1) "satisfaction of constraint '{0}' depends on itself";
// [temp.constr.atomic]/3: an atom substituted with concrete arguments that
// is still value-dependent means the substitution missed a level (WP-1740;
// spec/sema-templates.md, satisfaction): clang asserts on it, kiln reports
// an internal error rather than guess an answer.
sema_constraint_left_dependent = Error (1) "kiln: internal error: atomic constraint '{0}' is still value-dependent after substitution with concrete arguments";
sema_continue_from_cond_var_init = Error (0) "cannot jump from this continue statement to the loop increment; jump bypasses initialization of loop condition variable";
sema_continue_not_in_loop = Error (0) "'continue' statement not in loop statement";
sema_contract_const_modify = Error (1) "cannot modify '{0}' in a contract predicate: it is implicitly const";
sema_contract_coroutine_post_param = Error (1) "a postcondition of a coroutine cannot odr-use the non-reference parameter '{0}'";
sema_contract_deleted_or_defaulted = Error (1) "{0:deleted|defaulted} function cannot have function contract specifiers";
sema_contract_implicit_this = Error (1) "a {0:precondition of a constructor|postcondition of a destructor} cannot access a member through an implicit 'this'; write 'this->' explicitly";
sema_contract_only_implicit_capture = Error (1) "'{0}' is not implicitly captured by a contract assertion";
sema_contract_post_nonconst_param = Error (0) "a value parameter used in a postcondition must be const";
sema_contract_redecl_adds = Error (1) "declaration adds function contract specifiers to '{0}'";
sema_contract_redecl_mismatch = Error (1) "function contract specifiers of '{0}' do not match the previous declaration";
sema_contract_result_deduced = Error (0) "postcondition with a result name on a function with a deduced return type must appear on its definition";
sema_contract_result_void = Error (0) "function does not return a value to test";
sema_contract_virtual = Error (0) "function contract specifiers cannot be added to virtual functions";
sema_conv_deleted_ctor = Error (2) "conversion function from {0} to {1} invokes a deleted function";
sema_conv_function_with_complex_decl = Error (0) "cannot specify any part of a return type in the declaration of a conversion function; put the complete type after 'operator'";
sema_conv_not_member = Error (0) "conversion function must be a non-static member function";
sema_conv_params = Error (0) "conversion function cannot have any parameters";
sema_conv_return_type = Error (0) "conversion function cannot have a return type";
sema_conv_to_base = Warning [ClassConversion] (2) "conversion function converting {0} to its base class {1} will never be used";
sema_conv_to_self = Warning [ClassConversion] (1) "conversion function converting {0} to itself will never be used";
sema_conv_to_void = Warning [ClassConversion] (2) "conversion function converting {0} to {1} will never be used";
sema_conv_unsupported = Error (1) "{0} is not supported yet";
sema_conv_variadic = Error (0) "conversion function cannot be variadic";
sema_converting_pointer_to_int = Error (2) "incompatible pointer to integer conversion converting {0} to type {1}";
sema_converting_to_incompatible = Error (2) "converting {0} to incompatible type {1}";
sema_convertvector_incompatible_vector = Error (0) "first two arguments to __builtin_convertvector must have the same number of elements";
sema_convertvector_non_vector = Error (0) "first argument to __builtin_convertvector must be a vector";
sema_convertvector_non_vector_type = Error (0) "second argument to __builtin_convertvector must be of vector type";
sema_copy_capture_with_copy_default = Error (0) "'&' must precede a capture when the capture default is '='";
sema_copy_ctor_by_value = Error (0) "copy constructor must pass its first argument by reference";
// [dcl.fct.def.coroutine]: kiln-specific, stricter than clang (WP-1374)
sema_coroutine_dynamic_alloca = Error (1) "{0} in a coroutine is not supported: the coroutine frame cannot hold a dynamically sized stack allocation";
sema_coroutine_handle_missing_member = Error (1) "std::coroutine_handle must have a member named '{0}'";
sema_coroutine_invalid_func_context = Error (2) "'{1}' cannot be used in {0:a constructor|a destructor|the 'main' function|a constexpr function|a function with a deduced return type|a varargs function|a consteval function}";
sema_coroutine_outside_function = Error (1) "'{0}' cannot be used outside a function";
sema_coroutine_promise_final_suspend_requires_nothrow = Error (0) "the expression 'co_await __promise.final_suspend()' is required to be non-throwing";
sema_coroutine_promise_get_return_object_on_allocation_failure = Error (1) "{0}: 'get_return_object_on_allocation_failure()' must be a static member function";
sema_coroutine_promise_incompatible_return_functions = Error (1) "the coroutine promise type {0} declares both 'return_value' and 'return_void'";
sema_coroutine_promise_new_requires_nothrow = Error (1) "{0} is required to have a non-throwing noexcept specification when the promise type declares 'get_return_object_on_allocation_failure()'";
sema_coroutine_promise_type_incomplete = Error (1) "this function cannot be a coroutine: {0} is an incomplete type";
sema_coroutine_promise_unhandled_exception_required = Error (1) "{0} is required to declare the member 'unhandled_exception()'";
sema_coroutine_type_aware_allocator_ignored = Warning [CoroTypeAwareAllocationFunction] (1) "type aware {0} will not be used for coroutine allocation";
sema_coroutine_type_missing_specialization = Error (1) "this function cannot be a coroutine: missing definition of specialization {0}";
sema_coroutine_unevaluated_context = Error (1) "'{0}' cannot be used in an unevaluated context";
sema_coroutine_unfound_nothrow_new = Error (2) "unable to find {1:'::operator new(size_t, nothrow_t)'|'::operator new(size_t, align_val_t, nothrow_t)'} for {0}";
sema_coroutine_unusable_new = Error (2) "'operator new' provided by {0} is not usable with the function signature of {1}";
sema_coroutine_within_handler = Error (1) "'{0}' cannot be used in the handler of a try block";
sema_covariant_return_ambiguous = Error (4) "return type of virtual function '{0}' is not covariant with the return type of the function it overrides (ambiguous conversion from derived class {1} to base class {2}:{3})";
sema_covariant_return_inaccessible = Error (3) "invalid covariant return for virtual function: {0} is a {1:private|protected} base class of {2}";
sema_covariant_return_incomplete = Error (2) "return type of virtual function '{0}' is not covariant with the return type of the function it overrides ({1} is incomplete)";
// clang's text has no closing parenthesis.
sema_covariant_return_more_qualified = Error (3) "return type of virtual function '{0}' is not covariant with the return type of the function it overrides (class type {1} is more qualified than class type {2}";
sema_covariant_return_not_derived = Error (3) "return type of virtual function '{0}' is not covariant with the return type of the function it overrides ({1} is not derived from {2})";
sema_covariant_return_quals = Error (3) "return type of virtual function '{0}' is not covariant with the return type of the function it overrides ({1} has different qualifiers than {2})";
sema_cpu_dispatch_mismatch = Error (0) "'cpu_dispatch' function redeclared with different CPUs";
sema_cpu_specific_multiple_defs = Error (1) "multiple 'cpu_specific' functions cannot specify the same CPU: '{0}'";
sema_ctad_ambiguous = Error (1) "ambiguous deduction for template arguments of '{0}'";
sema_ctad_auto_not_allowed = Error (3) "use of {0} {1} requires template arguments; argument deduction not allowed {2:in function prototype|in non-static struct member|in struct member|in non-static union member|in union member|in non-static class member|in interface member|in exception declaration|in template parameter until C++17|in block literal|in template argument|in typedef|in type alias|in function return type|in conversion function type|here|in lambda parameter|in type allocated by 'new'|in K&R-style function parameter|in template parameter|in friend declaration|in function prototype that is not a function declaration|in requires expression parameter|in array declaration|in declaration of conversion function template}";
sema_ctad_compound_type = Error (1) "cannot {0} deduced class template specialization type";
// The type of the chosen guide keeps a requires-expression that waits for
// template arguments (WP-5676; spec/sema-templates.md §6.6): kiln's own,
// no substitution failure, so it prints in a SFINAE context too.
sema_ctad_copied_requires = Error (1) "kiln: internal error: class template argument deduction through '{0}' meets a requires-expression that waits for template arguments (not implemented)";
sema_ctad_deleted = Error (1) "class template argument deduction for '{0}' selected a deleted constructor";
sema_ctad_explicit_copy_list = Error (2) "class template argument deduction for '{0}' selected an explicit {1:constructor|deduction guide} for copy-list-initialization";
sema_ctad_no_viable = Error (1) "no viable constructor or deduction guide for deduction of template arguments of '{0}'";
sema_ctad_non_deducible_template = Error (2) "{0} {1} requires template arguments; argument deduction only allowed for class templates or alias templates";
sema_ctad_not_allowed = Error (1) "cannot use deduced class template specialization type {0} here";
sema_ctor_dtor_cannot_be = Error (2) "{0:constructor|destructor} cannot be declared '{1}'";
sema_ctor_dtor_qualifier = Error (2) "'{0}' qualifier is not allowed on a {1:constructor|destructor}";
sema_ctor_dtor_ref_qualifier = Error (2) "ref-qualifier '{0}' is not allowed on a {1:constructor|destructor}";
sema_ctor_explicit_copy_list = Error (0) "chosen constructor is explicit in copy-initialization";
sema_ctor_parm_shadows_field = WarningOff [ShadowFieldInConstructor] (3) "constructor parameter {0} shadows the field {1} of {2}";
sema_ctor_return_type = Error (0) "constructor cannot have a return type";
sema_cxx17_compat_adl_only_template_id = WarningOff [CxxPre20Compat] (0) "use of function template name with no prior declaration in function call with explicit template arguments is incompatible with C++ standards before C++20";
sema_cxx17_compat_adl_only_template_id_19 = WarningOff [CxxPre20Compat] (0) "use of function template name with no prior function template declaration in function call with explicit template arguments is incompatible with C++ standards before C++20";
// [namespace.std]/6: clang `warn_cxx20_compat_address_of_function_in_std` (pre-C++20).
sema_cxx20_compat_address_of_non_addressable_std_fn = Warning [Cxx20Compat] (0) "taking address of non-addressable standard library function is incompatible with C++20";
sema_cxx_ms_struct = WarningError [IncompatibleMsStruct] (0) "ms_struct may not produce Microsoft-compatible layouts for classes with base classes or virtual functions";
sema_dangling_field_param = Warning [DanglingField] (3) "binding reference member {0} to stack allocated {2:variable|parameter} {1}";
sema_dangling_field_param_addr = Warning [DanglingField] (3) "initializing pointer member {0} with the stack address of {2:variable|parameter} {1}";
sema_dangling_init_list = Warning [Dangling] (2) "array backing {0:initializer list subobject of local variable|local initializer list} {1} will be destroyed at the end of the full-expression";
sema_dangling_init_list_implicit = Warning [Dangling] (1) "array backing {0:initializer list subobject of local variable|local initializer list} will be destroyed at the end of the full-expression";
sema_dangling_lifetime_pointer = Warning [DanglingGsl] (0) "object backing the pointer will be destroyed at the end of the full-expression";
sema_dangling_lifetime_pointer_assignment = WarningOff [DanglingAssignmentGsl] (1) "object backing the pointer {0} will be destroyed at the end of the full-expression";
sema_dangling_lifetime_pointer_member = Warning [DanglingGsl] (1) "initializing pointer member {0} to point to a temporary object whose lifetime is shorter than the lifetime of the constructed object";
sema_dangling_member = Warning [DanglingField] (3) "{2:reference|backing array for 'std::initializer_list'} {1:|subobject of }member {0} {2:binds to|is} a temporary object whose lifetime is shorter than the lifetime of the constructed object";
sema_dangling_pointer_assignment = Warning [DanglingAssignment] (1) "object backing the pointer {0} will be destroyed at the end of the full-expression";
sema_dangling_variable = Warning [Dangling] (2) "temporary {0:whose address is used as value of|bound to} local {0:variable|reference} {1} will be destroyed at the end of the full-expression";
sema_dangling_variable_implicit = Warning [Dangling] (1) "temporary {0:whose address is used as value of|implicitly bound to} local {0:variable|reference} will be destroyed at the end of the full-expression";
sema_dangling_variable_member = Warning [Dangling] (2) "temporary {0:whose address is used as value of|bound to} {0:|reference }member of local variable {1} will be destroyed at the end of the full-expression";
sema_dangling_variable_member_implicit = Warning [Dangling] (1) "temporary {0:whose address is used as value of|implicitly bound to} {0:|reference }member of local variable will be destroyed at the end of the full-expression";
sema_decimal_unsupported = Error (0) "GNU decimal type extension not supported";
sema_decl_attribute_on_stmt = Error (1) "'{0}' attribute cannot be applied to a statement";
sema_decl_in_param_list = Warning [Visibility] (1) "declaration of {0} will not be visible outside of this function";
sema_decl_negative_array_size = Error (1) "'{0}' declared as an array with a negative size";
sema_decl_shadow = WarningOff [Shadow] (2) "declaration shadows a {0:structured binding|local variable|variable in {1}|static data member of {1}|field of {1}|typedef in {1}|type alias in {1}}";
sema_decl_shadow_uncaptured_local = WarningOff [ShadowUncapturedLocal] (2) "declaration shadows a {0:structured binding|local variable|variable in {1}|static data member of {1}|field of {1}|typedef in {1}|type alias in {1}}";
sema_declspec_attribute_ignored = Warning [IgnoredAttributes] (2) "attribute {0} is ignored, place it after \"{1}\" to apply attribute to type declaration";
sema_decltype_auto_cannot_be_combined = Error (0) "'decltype(auto)' cannot be combined with other type specifiers";
sema_decltype_auto_compound = Error (1) "cannot form {0:pointer to|reference to|array of} 'decltype(auto)'";
// ----- WP-1135 (clang `err_decltype_auto_function_declarator_not_declaration`)
sema_decltype_auto_function_declarator = Error (0) "'decltype(auto)' can only be used as a return type in a function declaration";
sema_decltype_auto_initializer_list = Error (0) "cannot deduce 'decltype(auto)' from initializer list";
sema_decltype_in_declarator = Error (0) "a 'decltype' specifier cannot be used in a declarative nested name specifier";
sema_decomp_decl_ambiguous_base = Error (2) "cannot bind members of ambiguous base class {1} of {0}";
sema_decomp_decl_ambiguous_base_19 = Error (2) "cannot decompose members of ambiguous base class {1} of {0}";
sema_decomp_decl_anon_union_member = Error (2) "cannot bind class type {0} because it has an anonymous {1:struct|union} member";
sema_decomp_decl_anon_union_member_19 = Error (2) "cannot decompose class type {0} because it has an anonymous {1:struct|union} member";
sema_decomp_decl_cond = ExtWarn [Cxx26Extensions] (0) "structured binding declaration in a condition is a C++2c extension";
sema_decomp_decl_cond_array = Error (0) "an array type is not allowed here";
sema_decomp_decl_cond_binding = ExtWarn [BindingInCondition] (0) "ISO C++17 does not permit structured binding declaration in a condition";
sema_decomp_decl_constraint = Error (0) "structured binding declaration cannot be declared with constrained 'auto'";
sema_decomp_decl_constraint_19 = Error (0) "decomposition declaration cannot be declared with constrained 'auto'";
sema_decomp_decl_context = Error (0) "structured binding declaration not permitted in this context";
sema_decomp_decl_context_19 = Error (0) "decomposition declaration not permitted in this context";
sema_decomp_decl_inaccessible_base = Error (2) "cannot bind members of inaccessible base class {1} of {0}";
sema_decomp_decl_inaccessible_base_19 = Error (2) "cannot decompose members of inaccessible base class {1} of {0}";
sema_decomp_decl_inaccessible_field = Error (3) "cannot bind {0:private|protected} member '{1}' of {2}";
sema_decomp_decl_inaccessible_field_19 = Error (3) "cannot decompose {0:private|protected} member '{1}' of {2}";
sema_decomp_decl_lambda = Error (1) "cannot bind lambda closure type {0}";
sema_decomp_decl_lambda_19 = Error (1) "cannot decompose lambda closure type {0}";
sema_decomp_decl_multiple_bases_with_members = Error (3) "cannot bind class type {0}: {1} {2} have non-static data members";
sema_decomp_decl_multiple_bases_with_members_19 = Error (3) "cannot decompose class type {0}: {1} {2} have non-static data members";
sema_decomp_decl_multiple_packs = Error (0) "multiple packs in structured binding declaration";
sema_decomp_decl_not_alone = Error (0) "structured binding declaration must be the only declaration in its group";
sema_decomp_decl_not_alone_19 = Error (0) "decomposition declaration must be the only declaration in its group";
sema_decomp_decl_parens = Error (0) "structured binding declaration cannot be declared with parentheses";
sema_decomp_decl_parens_19 = Error (0) "decomposition declaration cannot be declared with parentheses";
sema_decomp_decl_requires_init = Error (1) "structured binding declaration '{0}' requires an initializer";
sema_decomp_decl_requires_init_19 = Error (1) "decomposition declaration '{0}' requires an initializer";
sema_decomp_decl_spec = Error (1) "structured binding declaration cannot be declared {0}";
sema_decomp_decl_spec_19 = Error (1) "decomposition declaration cannot be declared {0}";
sema_decomp_decl_template = Error (0) "structured binding declaration cannot be a template";
sema_decomp_decl_template_19 = Error (0) "decomposition declaration template not supported";
sema_decomp_decl_tuple_element_not_specialized = Error (1) "cannot bind this type; 'std::tuple_element<{0}>::type' does not name a type";
sema_decomp_decl_tuple_element_not_specialized_19 = Error (1) "cannot decompose this type; 'std::tuple_element<{0}>::type' does not name a type";
sema_decomp_decl_tuple_size_not_constant = Error (1) "cannot bind this type; 'std::tuple_size<{0}>::value' is not a valid integral constant expression";
sema_decomp_decl_tuple_size_not_constant_19 = Error (1) "cannot decompose this type; 'std::tuple_size<{0}>::value' is not a valid integral constant expression";
sema_decomp_decl_type = Error (1) "structured binding declaration cannot be declared with type {0}; declared type must be 'auto' or reference to 'auto'";
sema_decomp_decl_type_19 = Error (1) "decomposition declaration cannot be declared with type {0}; declared type must be 'auto' or reference to 'auto'";
sema_decomp_decl_unbindable_type = Error (2) "cannot bind {0:union|non-class, non-array} type {1}";
sema_decomp_decl_unbindable_type_19 = Error (2) "cannot decompose {0:union|non-class, non-array} type {1}";
sema_decomp_decl_wrong_number_bindings = Error (3) "type {0} binds to {1}, but {2} provided";
sema_decomp_decl_wrong_number_bindings_19 = Error (3) "type {0} decomposes into {1}, but {2} provided";
sema_decrement_bool = Error (0) "cannot decrement expression of type bool";
sema_deduced_nttp_type_mismatch = Error (2) "deduced non-type template argument does not have the same type as the corresponding template parameter ({0} vs {1})";
sema_deduced_return_type_cxx14 = Error (0) "deduced return types are a C++14 extension";
sema_deduction_guide_friend = Error (0) "cannot declare a deduction guide as a friend";
sema_deduction_guide_not_deducible = Error (1) "deduction guide template contains {0:a template parameter|template parameters} that cannot be deduced";
// WP-1471: clang err_deduction_guide_redeclared.
sema_deduction_guide_redeclared = Error (0) "redeclaration of deduction guide";
// WP-3272: [temp.deduct.guide]/3, clang err_deduction_guide_wrong_access
// and err_deduction_guide_wrong_scope.
sema_deduction_guide_wrong_access = Error (0) "deduction guide has different access from the corresponding member template";
sema_deduction_guide_wrong_scope = Error (1) "deduction guide must be declared in the same scope as template '{0}'";
sema_deep_exception_specs_differ = Error (1) "exception specifications of {0:return|argument} types differ";
// [dcl.fct.default]/4, /6 (WP-1470): default arguments added by a
// redeclaration (clang `err_param_default_argument_template_redecl`,
// `err_param_default_argument_member_template_redecl`).
sema_default_arg_added_member_of_template = Error (0) "default arguments cannot be added to an out-of-line definition of a member of a class template";
sema_default_arg_added_template = Error (0) "default arguments cannot be added to a function template that has already been declared";
sema_default_arg_declared_later = Error (2) "use of default argument to function {0} that is declared later in class {1}";
sema_default_arg_in_partial_spec = Error (0) "default template argument in a class template partial specialization";
// [dcl.fct.default]/6 (WP-1470; clang `err_param_default_argument_makes_ctor_special`).
sema_default_arg_makes_ctor_special = Error (1) "addition of default argument on redeclaration makes this constructor a {0:default|copy|move} constructor";
sema_default_arg_recursive = Error (0) "recursive evaluation of default argument";
sema_default_arg_redefinition = Error (0) "redefinition of default argument";
sema_default_init_const = Error (1) "default initialization of an object of const type {0}";
sema_default_init_const_no_ctor = Error (1) "default initialization of an object of const type {0} without a user-provided default constructor";
sema_default_member_init_not_yet_parsed = Error (2) "default member initializer for {1} needed within definition of enclosing class {0} outside of member functions";
sema_default_not_in_switch = Error (0) "'default' statement not in switch statement";
sema_default_not_special = Error (1) "only special member functions {0:|and comparison operators }may be defaulted";
sema_defaulted_assign_return = Error (2) "explicitly-defaulted {0:copy|move} assignment operator must return {1}";
sema_defaulted_cmp_cannot_deduce_undeduced_auto = Error (2) "return type of defaulted 'operator<=>' cannot be deduced because three-way comparison for {0:|member |base class }{1} has a deduced return type and is not yet defined";
sema_defaulted_cmp_constexpr_mismatch = Error (2) "defaulted definition of {0:equality|three-way|equality|relational} comparison operator cannot be declared {1:constexpr|consteval} because it invokes a non-constexpr comparison function";
sema_defaulted_cmp_constexpr_mismatch_19 = Error (2) "defaulted definition of {0:equality|three-way|equality|relational} comparison operator cannot be declared {1:constexpr|consteval} because it invokes a non-constexpr comparison function ";
sema_defaulted_cmp_constexpr_mismatch_implicit = Error (1) "defaulted definition of three-way comparison operator cannot be declared {0:constexpr|consteval} because for which the corresponding implicit 'operator=='  invokes a non-constexpr comparison function";
sema_defaulted_cmp_constexpr_mismatch_implicit_19 = Error (1) "defaulted definition of three-way comparison operator cannot be declared {0:constexpr|consteval} because for which the corresponding implicit 'operator=='  invokes a non-constexpr comparison function ";
sema_defaulted_cmp_deduced_return = Error (2) "deduced return type for defaulted {0:equality|three-way|equality|relational} comparison operator must be 'auto', not {1}";
sema_defaulted_cmp_deleted = Warning [DefaultedFunctionDeleted] (1) "explicitly defaulted {0:equality|three-way|equality|relational} comparison operator is implicitly deleted";
sema_defaulted_cmp_non_const = Error (1) "defaulted member {0:equality|three-way|equality|relational} comparison operator must be const-qualified";
sema_defaulted_cmp_non_first_deletes = Error (1) "defaulting {0} would delete it after its first declaration";
sema_defaulted_cmp_non_first_in_class = Error (1) "defaulting this {0:equality|three-way|equality|relational} comparison operator is not allowed because it was already declared outside the class";
sema_defaulted_cmp_not_friend = Error (3) "{0:equality|three-way|equality|relational} comparison operator is not a friend of {1:|incomplete class }{2}";
sema_defaulted_cmp_param = Error (5) "invalid parameter type for defaulted {0:equality|three-way|equality|relational} comparison operator; found {1}, expected {2}{3:| or {4}}";
sema_defaulted_cmp_param_mismatch = Error (3) "parameters for defaulted {0:equality|three-way|equality|relational} comparison operator must have the same type (found {1} vs {2})";
sema_defaulted_cmp_param_unknown = Error (2) "invalid parameter type for non-member defaulted {0:equality|three-way|equality|relational} comparison operator; found {1}, expected class or reference to a constant class";
sema_defaulted_cmp_ref_qual = Error (0) "ref-qualifier '&&' is not allowed on a defaulted comparison operator";
sema_defaulted_cmp_return = Error (2) "return type for defaulted {0:equality|three-way|equality|relational} comparison operator must be 'bool', not {1}";
sema_defaulted_cmp_template = Error (0) "comparison operator template cannot be defaulted";
sema_defaulted_cmp_volatile = Error (0) "defaulted comparison function must not be volatile";
sema_defaulted_constexpr_incorrect = Error (2) "defaulted definition of {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} cannot be marked {1:constexpr|consteval} before C++23";
sema_defaulted_constexpr_with_vbase = Error (1) "{0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} cannot be 'constexpr' in a class with virtual base class";
sema_defaulted_copy_assign_not_ref = Error (0) "the parameter for an explicitly-defaulted copy assignment operator must be an lvalue reference type";
sema_defaulted_default_args = Error (1) "an explicitly-defaulted {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} cannot have default arguments";
sema_defaulted_deleted = Warning [DefaultedFunctionDeleted] (1) "explicitly defaulted {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} is implicitly deleted";
// [dcl.fct.def.default]/2 before C++20 (P0641) and for a declaration that
// is not the first: a type the implicit declaration would not have (clang
// `err_defaulted_special_member_*`; WP-1470).
sema_defaulted_special_member_copy_const_param = Error (1) "the parameter for this explicitly-defaulted copy {0:constructor|assignment operator} is const, but a member or base requires it to be non-const";
sema_defaulted_special_member_move_const_param = Error (1) "the parameter for an explicitly-defaulted move {0:constructor|assignment operator} may not be const";
sema_defaulted_special_member_quals = Error (2) "an explicitly-defaulted {0:copy|move} assignment operator may not have 'const'{1:|, 'constexpr'} or 'volatile' qualifiers";
sema_defaulted_special_member_variadic = Error (1) "an explicitly-defaulted {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} cannot be variadic";
sema_defaulted_special_member_volatile_param = Error (1) "the parameter for an explicitly-defaulted {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor} may not be volatile";
sema_define_explicitly_defaulted_member = Error (1) "definition of explicitly defaulted {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor|function}";
sema_define_implicit_member = Error (1) "definition of implicitly declared {0:default constructor|copy constructor|move constructor|copy assignment operator|move assignment operator|destructor|function}";
sema_delegating_ctor_cycle = WarningError [DelegatingCtorCycles] (1) "constructor for {0} creates a delegation cycle";
sema_delete_ambiguous_conversion = Error (1) "ambiguous conversion of delete expression of type {0} to a pointer";
sema_delete_array_type = Warning (1) "'delete' applied to a pointer-to-array type {0} treated as 'delete[]'";
sema_delete_explicit_conversion = Error (2) "converting delete expression from type {0} to type {1} invokes an explicit conversion function";
sema_delete_incomplete = Error (1) "cannot delete pointer to incomplete type {0}";
sema_delete_incomplete_class = Error (1) "deleting incomplete class type {0}; no conversions to pointer type";
sema_delete_incomplete_warn = Warning [DeleteIncomplete] (1) "deleting pointer to incomplete type {0} is incompatible with C++2c and may cause undefined behavior";
sema_delete_operand = Error (1) "cannot delete expression of type {0}";
sema_delete_void_ptr_warn = Warning [DeleteIncomplete] (1) "cannot delete expression with pointer-to-'void' type {0}";
sema_deleted_inherited_ctor_use = Error (2) "constructor inherited by {0} from base class {1} is implicitly deleted";
sema_deleted_main = Error (0) "'main' is not allowed to be deleted";
sema_deleted_not_first = Error (0) "deleted definition must be first declaration";
sema_deleted_overrides = Error (2) "{0:deleted|non-deleted} function '{1}' cannot override a {0:non-deleted|deleted} function";
sema_dependent_friend_spec_no_candidate = Error (0) "no candidate function template was found for dependent friend function template specialization";
sema_dependent_member_spec_no_candidate = Error (0) "no candidate function template was found for dependent member function template specialization";
sema_depr_array_comparison = Warning [DeprecatedArrayCompare] (0) "comparison between two arrays is deprecated; to compare array addresses, use unary '+' to decay operands to pointers";
sema_deprecated = Warning [DeprecatedDeclarations] (1) "'{0}' is deprecated";
sema_deprecated_anonymous_namespace = Warning [IgnoredAttributes] (0) "'deprecated' attribute on anonymous namespace ignored";
sema_deprecated_builtin = Warning [DeprecatedBuiltins] (2) "builtin {0} is deprecated; use {1} instead";
sema_deprecated_comma_subscript = Warning [DeprecatedCommaSubscript] (0) "top-level comma expression in array subscript is deprecated in C++20 and unsupported in C++23";
sema_deprecated_copy = WarningOff [DeprecatedCopy] (2) "definition of implicit copy {1:constructor|assignment operator} for {0} is deprecated because it has a user-declared copy {1:assignment operator|constructor}";
sema_deprecated_copy_with_dtor = WarningOff [DeprecatedCopyWithDtor] (2) "definition of implicit copy {1:constructor|assignment operator} for {0} is deprecated because it has a user-declared destructor";
sema_deprecated_copy_with_user_provided_copy = WarningOff [DeprecatedCopyWithUserProvidedCopy] (2) "definition of implicit copy {1:constructor|assignment operator} for {0} is deprecated because it has a user-provided copy {1:assignment operator|constructor}";
sema_deprecated_copy_with_user_provided_dtor = WarningOff [DeprecatedCopyWithUserProvidedDtor] (2) "definition of implicit copy {1:constructor|assignment operator} for {0} is deprecated because it has a user-provided destructor";
// clang 22 (CWG2521, [over.literal]/1, [depr.lit]): default-on; emitted at
// -fclang-compat=22 only (clang 19 has it DefaultIgnore).
sema_deprecated_literal_operator_id = Warning [DeprecatedLiteralOperator] (1) "identifier '{0}' preceded by whitespace in a literal operator declaration is deprecated";
sema_deprecated_msg = Warning [DeprecatedDeclarations] (2) "'{0}' is deprecated: {1}";
// clang `warn_deprecated_register`: C++11 and C++14 ([depr.register] of
// C++11; WP-1467)
sema_deprecated_register = Warning [DeprecatedRegister] (0) "'register' storage class specifier is deprecated and incompatible with C++17";
// [depr.string]: C++98's deprecated conversion of a narrow or wide
// string literal to a pointer to non-const (clang
// `warn_deprecated_string_literal_conversion`).
sema_deprecated_string_literal_conversion = Warning [Cxx11CompatDeprecatedWritableStr] (1) "conversion from string literal to {0} is deprecated";
sema_deprecated_this_capture = Warning [DeprecatedThisCapture] (0) "implicit capture of 'this' with a capture default of '=' is deprecated";
// WP-432: [depr.volatile.type] (C++20): clang `warn_deprecated_simple_assign_volatile`,
// `warn_deprecated_volatile_structured_binding`,
// `warn_deprecated_increment_decrement_volatile`.
sema_deprecated_volatile_assign = Warning [DeprecatedVolatile] (1) "use of result of assignment to object of volatile-qualified type {0} is deprecated";
sema_deprecated_volatile_binding = Warning [DeprecatedVolatile] (0) "volatile qualifier in structured binding declaration is deprecated";
sema_deprecated_volatile_incdec = Warning [DeprecatedVolatile] (2) "{0:increment|decrement} of object of volatile-qualified type {1} is deprecated";
sema_deprecated_volatile_param = Warning [DeprecatedVolatile] (1) "volatile-qualified parameter type {0} is deprecated";
sema_deprecated_volatile_return = Warning [DeprecatedVolatile] (1) "volatile-qualified return type {0} is deprecated";
sema_dereference_incomplete_type = Error (1) "dereference of pointer to incomplete type {0}";
sema_designated_init_array = ExtWarn [C99Designator] (0) "array designators are a C99 extension";
sema_designated_init_brace_elision = ExtWarn [C99Designator] (0) "brace elision for designated initializer is a C99 extension";
sema_designated_init_c89 = Extension [C99Designator] (0) "designated initializers are a C99 feature";
sema_designated_init_mixed = ExtWarn [C99Designator] (0) "mixture of designated and non-designated initializers in the same initializer list is a C99 extension";
sema_designated_init_nested = ExtWarn [C99Designator] (0) "nested designators are a C99 extension";
sema_designated_init_non_aggregate = Error (1) "initialization of non-aggregate type {0} with a designated initializer list";
sema_designated_init_reordered = ExtWarn [ReorderInitList] (2) "ISO C++ requires field designators to be specified in declaration order; field {1} will be initialized after field {0}";
sema_destroying_operator_delete_dependent_param_type = Error (2) "destroying '{0}' cannot take a dependent type as its 1st parameter; use {1} instead";
sema_destroying_operator_delete_dependent_param_type_19 = Error (2) "'{0}' cannot take a dependent type as first parameter; use {1} instead";
sema_destroying_operator_delete_not_usual = Error (0) "destroying operator delete can have only an optional size and optional alignment parameter";
sema_destroying_operator_delete_param_type = Error (2) "1st parameter of destroying '{0}' must have type {1}";
sema_destroying_operator_delete_param_type_19 = Error (2) "first parameter of '{0}' must have type {1}";
// WP-1471: clang err_destructor_template ([class.dtor]/1).
sema_destructor_template = Error (0) "destructor cannot be declared as a template";
sema_diagnose_if_invalid_diagnostic_type = Error (0) "invalid diagnostic type for 'diagnose_if'; use \"error\" or \"warning\" instead";
sema_diagnose_if_succeeded_error = Error (1) "{0}";
sema_diagnose_if_succeeded_warning = Warning [UserDefinedWarnings] (1) "{0}";
sema_different_asm_label = Error (0) "conflicting asm label";
sema_different_language_linkage = Error (1) "declaration of '{0}' has a different language linkage";
sema_dimension_expr_not_const = Error (0) "dimension expression does not evaluate to a constant unsigned int";
sema_dispatch_body_ignored = Warning [FunctionMultiversion] (0) "body of cpu_dispatch function will be ignored";
sema_distant_exception_spec = Error (0) "exception specifications are not allowed beyond a single level of indirection";
sema_division_by_zero = Warning [DivisionByZero] (1) "{0} by zero is undefined";
sema_does_not_refer_to_template = Error (1) "'{0}' does not refer to a template";
sema_dtor_access_base = Error (2) "base class {0} has {1:private|protected} destructor";
sema_dtor_access_field = Error (2) "field of type {0} has {1:private|protected} destructor";
sema_dtor_access_var = Error (2) "variable of type {0} has {1:private|protected} destructor";
sema_dtor_class_name = Error (0) "expected the class name after '~' to name the enclosing class";
sema_dtor_name_not_template = Error (1) "destructor name '{0}' does not refer to a template";
sema_dtor_name_undeclared = Error (1) "undeclared identifier '{0}' in destructor name";
sema_dtor_not_member = Error (0) "destructor must be a non-static member function";
sema_dtor_params = Error (0) "destructor cannot have any parameters";
sema_dtor_return_type = Error (0) "destructor cannot have a return type";
sema_dtor_type_mismatch = Error (2) "destructor type {0} in object destruction expression does not match the type {1} of the object being destroyed";
sema_dtor_typedef_name = WarningError [DtorTypedef] (2) "destructor cannot be declared using a {1:typedef|type alias} {0} of the class name";
sema_dtor_undeclared_name = Error (1) "undeclared identifier '{0}' in destructor name";
sema_dtor_variadic = Error (0) "destructor cannot be variadic";
sema_duplicate_asm_operand_name = Error (1) "duplicate use of asm operand name \"{0}\"";
// clang `warn_duplicate_attribute` (`mergeErrorAttr`; WP-4308).
sema_duplicate_attribute = Warning [IgnoredAttributes] (1) "attribute '{0}' is already applied with different arguments";
sema_duplicate_case = Error (1) "duplicate case value '{0}'";
sema_duplicate_member = Error (1) "duplicate member '{0}'";
sema_duplicate_target_attribute = Warning [IgnoredAttributes] (1) "duplicate '{0}' in the 'target' attribute string; 'target' attribute ignored";
sema_duplicate_vector_components_not_mlvalue = Error (0) "vector is not assignable (contains duplicate components)";
sema_dynamic_cast_bad_target = Error (1) "invalid target type {0} for dynamic_cast; target type must be a reference or pointer type to a defined class";
sema_dynamic_cast_incomplete = Error (1) "{0} is an incomplete type";
sema_dynamic_cast_no_rtti = Error (0) "use of dynamic_cast requires -frtti";
sema_dynamic_cast_not_class = Error (1) "{0} is not a class type";
sema_dynamic_cast_not_polymorphic = Error (1) "{0} is not polymorphic";
sema_dynamic_cast_not_ptr = Error (2) "cannot use dynamic_cast to convert from {0} to {1}";
sema_dynamic_cast_rvalue_to_ref = Error (1) "dynamic_cast from rvalue to reference type {0}";
sema_dynamic_exception_spec = WarningError [DynamicExceptionSpec] (0) "ISO C++17 does not allow dynamic exception specifications";

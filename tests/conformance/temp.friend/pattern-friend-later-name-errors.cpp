// [namespace.memdef]/3, [temp.friend]/1, [basic.scope.scope]/4: must-reject
// counterparts to pattern-friend-later-name-valid.cpp. A friend function or
// function template declared in a non-template class or an instantiated class
// template specialization inhabits the enclosing namespace scope and conflicts
// with a variable, enumerator, anonymous union member, block-scope extern
// variable, or conflicting return-type declaration of the same name. A
// matching namespace-scope declaration after an uninstantiated pattern friend
// makes the function visible and conflicts with a subsequent variable.
// Verified against clang 19 and clang 22.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 48:5 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 46:42 note "previous definition is here"
//@ diag: 52:42 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 54:8 note "in instantiation of template class 'var_then_inst_fn::C<int>' requested here"
//@ diag: 53:5 note "previous definition is here"
//@ diag: 59:5 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 58:24 note "previous definition is here"
//@ diag: 65:5 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 63:61 note "previous definition is here"
//@ diag: 69:61 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 71:8 note "in instantiation of template class 'var_then_inst_ft::C<int>' requested here"
//@ diag: 70:5 note "previous definition is here"
//@ diag: 76:5 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 75:43 note "previous definition is here"
//@ diag: 82:5 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 81:6 note "previous definition is here"
//@ diag: 87:5 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 86:6 note "previous definition is here"
//@ diag: 92:5 error "redefinition of 'fresh'"
//@ diag: 91:5 note "previous definition is here"
//@ diag: 97:5 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 96:24 note "previous declaration is here"
//@ diag: 103:5 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 101:42 note "previous declaration is here"
//@ diag: 108:10 error "redefinition of 'fresh'"
//@ diag: 107:24 note "previous definition is here"
//@ diag: 113:20 error "member of anonymous union redeclares 'fresh'"
//@ diag: 112:24 note "previous declaration is here"
//@ diag: 118:23 error "redefinition of 'fresh' as different kind of symbol"
//@ diag: 117:24 note "previous definition is here"
//@ diag: 123:12 error "use of undeclared identifier 'hidden_only'"

namespace inst_fn_then_var {
template <class T> class C { friend void fresh(int); };
C<int> c;
int fresh;
}

namespace var_then_inst_fn {
template <class T> class C { friend void fresh(int); };
int fresh;
C<int> c;
}

namespace nontmpl_fn_then_var {
struct S { friend void fresh(int); };
int fresh;
}

namespace inst_ft_then_var {
template <class T> class C { template <class U> friend void fresh(U); };
C<int> c;
int fresh;
}

namespace var_then_inst_ft {
template <class T> class C { template <class U> friend void fresh(U); };
int fresh;
C<int> c;
}

namespace nontmpl_ft_then_var {
struct S { template <class U> friend void fresh(U); };
int fresh;
}

namespace pattern_then_fn_then_var {
template <class T> class C { friend void fresh(int); };
void fresh(int);
int fresh;
}

namespace visible_fn_then_var {
void fresh(int);
int fresh;
}

namespace two_vars {
int fresh;
int fresh;
}

namespace nontmpl_ret_conflict {
struct S { friend void fresh(int); };
int fresh(int);
}

namespace inst_ret_conflict {
template <class T> class C { friend void fresh(int); };
C<int> c;
int fresh(int);
}

namespace nontmpl_enum_conflict {
struct S { friend void fresh(int); };
enum E { fresh };
}

namespace nontmpl_anon_union_conflict {
struct S { friend void fresh(int); };
static union { int fresh; };
}

namespace nontmpl_block_extern_conflict {
struct S { friend void fresh(int); };
void g() { extern int fresh; }
}

namespace hidden_not_visible_ordinary {
struct S { friend void hidden_only(int); };
void g() { hidden_only(1); }
}

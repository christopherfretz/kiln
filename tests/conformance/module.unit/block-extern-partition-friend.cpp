// [basic.link]/11, [module.unit]/7: the units of a module declare one function,
// so a friend conflicts with the block-scope declaration in a partition, also
// a friend that an instantiation declares. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ module: be_f:p=Inputs/block-extern-friend-part.cppm
//@ strict-diags
//@ diag: 13:51 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 14:17 note "in instantiation of template class 'Set<int>' requested here"
//@ diag: 15:23 error "functions that differ only in their return type cannot be overloaded"
export module be_f;
import :p;
export template <class T> struct Set { friend int h(T); };
export Set<int> s;
struct S { friend int k(int); };

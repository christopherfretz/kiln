// [temp.expl.spec], [temp.explicit], [over.oper.general]/6, [temp.names]/5,
// [temp.spec.partial.general]/1, [basic.stc.dynamic.allocation]/1,
// [basic.stc.dynamic.deallocation]/1: negative diagnostics for `operator new`,
// `operator new[]`, `operator delete`, and `operator delete[]` declarator-ids:
// variable/data-member/typedef names, missing prior template, missing
// `template<>` header, partial specialization, `Q::template operator` without
// a template-argument-list, and `static`/`extern` storage classes on explicit
// specializations (WP-4876).
//@ verify
//@ std: c++20
//@ args: -ferror-limit=0

using size_t = decltype(sizeof(0));

struct Tag {};

// Operator names cannot name variables, data members, or typedefs.
int operator delete = 0;         // expected-error {{'operator delete' cannot be the name of a variable or data member}}
void* operator new = nullptr;    // expected-error {{'operator new' cannot be the name of a variable or data member}}
int operator new[] = 0;          // expected-error {{'operator new[]' cannot be the name of a variable or data member}}
int operator delete[] = 0;       // expected-error {{'operator delete[]' cannot be the name of a variable or data member}}
typedef void operator delete(void*, Tag*); // expected-error {{typedef name must be an identifier}}

struct BadMembers {
  int operator delete;           // expected-error {{'operator delete' cannot be the name of a variable or data member}}
};

// Explicit specialization / instantiation before any matching template exists.
template <> void* operator new<Tag>(size_t, Tag*);           // expected-error {{no function template matches function template specialization 'operator new'}}
template <> void operator delete<Tag>(void*, Tag*) noexcept; // expected-error {{no function template matches function template specialization 'operator delete'}}
template <> static void operator delete<Tag>(void*, Tag*) noexcept {} // expected-warning {{explicit specialization cannot have a storage class}} expected-error {{no function template matches function template specialization 'operator delete'}}
template void* operator new[]<Tag>(size_t, Tag*);            // expected-error {{explicit instantiation of 'operator new[]' does not refer to a function template, variable template, member function, member class, or static data member}}
template void operator delete[]<Tag>(void*, Tag*) noexcept;  // expected-error {{explicit instantiation of 'operator delete[]' does not refer to a function template, variable template, member function, member class, or static data member}}

// Declare the four allocation/deallocation function templates.
template <class T> void* operator new(size_t, T*);
template <class T> void* operator new[](size_t, T*);
template <class T> void operator delete(void*, T*) noexcept; // expected-note {{candidate template ignored: substitution failure [with T = StaticTag]}}
template <class T> void operator delete[](void*, T*) noexcept;

// Template-id without `template<>` header.
void* operator new<Tag>(size_t, Tag*);           // expected-error {{template specialization requires 'template<>'}}
void operator delete<Tag>(void*, Tag*) noexcept; // expected-error {{template specialization requires 'template<>'}}

// Operator template-id used as a variable name (with or without `template<>`).
int operator delete<Tag> = 0;             // expected-error {{'operator delete' cannot be the name of a variable or data member}}
template <> int operator delete<Tag> = 0; // expected-error {{'operator delete' cannot be the name of a variable or data member}}

// Function template partial specialization is not allowed.
template <class T> void operator delete<T*>(void*, T*) noexcept {} // expected-error {{function template partial specialization is not allowed}}

// Class scope: `Q::template operator` without `<...>`, missing `template<>`,
// and too few `template<>` headers for a class template member.
struct A {
  template <class T> static void* operator new[](size_t, T*);
  template <class T> static void operator delete(void*, T*) noexcept;
};

void* A::template operator new[](size_t);        // expected-error {{expected unqualified-id}}
void A::template operator delete(void*);         // expected-error {{expected unqualified-id}}
void A::operator delete<Tag>(void*, Tag*) noexcept {} // expected-error {{template specialization requires 'template<>'}}

template <class U>
struct C {
  template <class T> static void operator delete(void*, T*) noexcept;
};

template <>
void C<int>::operator delete<Tag>(void*, Tag*) noexcept {} // expected-error {{template specialization requires 'template<>'}}

// Global explicit specializations cannot be declared `static`; marking the
// specialization invalid also rejects a follow-on `inline` redeclaration.
struct StaticTag {};
template <> static void* operator new<StaticTag>(size_t, StaticTag*) { void* p = nullptr; return p; } // expected-warning {{explicit specialization cannot have a storage class}} expected-error {{'operator new' cannot be declared static in global scope}}
template <> static void* operator new[]<StaticTag>(size_t, StaticTag*) { void* p = nullptr; return p; } // expected-warning {{explicit specialization cannot have a storage class}} expected-error {{'operator new[]' cannot be declared static in global scope}}
template <> static void operator delete<StaticTag>(void*, StaticTag*) noexcept {} // expected-warning {{explicit specialization cannot have a storage class}} expected-error {{'operator delete' cannot be declared static in global scope}}
template <> static void operator delete[]<StaticTag>(void*, StaticTag*) noexcept {} // expected-warning {{explicit specialization cannot have a storage class}} expected-error {{'operator delete[]' cannot be declared static in global scope}}
template <> inline void operator delete<StaticTag>(void*, StaticTag*) noexcept {} // expected-error {{no function template matches function template specialization 'operator delete'}}

// `extern` on global explicit specializations only warns about the storage class.
struct ExternTag {};
template <> extern void* operator new<ExternTag>(size_t, ExternTag*) { void* p = nullptr; return p; } // expected-warning {{explicit specialization cannot have a storage class}}
template <> extern void* operator new[]<ExternTag>(size_t, ExternTag*) { void* p = nullptr; return p; } // expected-warning {{explicit specialization cannot have a storage class}}
template <> extern void operator delete<ExternTag>(void*, ExternTag*) noexcept {} // expected-warning {{explicit specialization cannot have a storage class}}
template <> extern void operator delete[]<ExternTag>(void*, ExternTag*) noexcept {} // expected-warning {{explicit specialization cannot have a storage class}}

// Out-of-class `static` on a member explicit specialization is an error
// (without invalidating the specialization), while in-class `static` only warns.
struct ClassStaticTag {};
template <> static void A::operator delete<ClassStaticTag>(void*, ClassStaticTag*) noexcept; // expected-warning {{explicit specialization cannot have a storage class}} expected-error {{'static' can only be specified inside the class definition}}
template <> inline void A::operator delete<ClassStaticTag>(void*, ClassStaticTag*) noexcept {}

struct InClassStatic {
  template <class T> static void operator delete(void*, T*) noexcept;
  template <> static void operator delete<ClassStaticTag>(void*, ClassStaticTag*) noexcept {} // expected-warning {{explicit specialization cannot have a storage class}}
};

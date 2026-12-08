// [temp.expl.spec], [temp.explicit], [over.oper.general]/6, [temp.names]/5,
// [temp.spec.partial.general]/1: negative diagnostics for `operator new`,
// `operator new[]`, `operator delete`, and `operator delete[]` declarator-ids:
// variable/data-member/typedef names, missing prior template, missing
// `template<>` header, partial specialization, and `Q::template operator`
// without a template-argument-list (WP-4876).
//@ verify
//@ std: c++20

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
template void* operator new[]<Tag>(size_t, Tag*);            // expected-error {{explicit instantiation of 'operator new[]' does not refer to a function template, variable template, member function, member class, or static data member}}
template void operator delete[]<Tag>(void*, Tag*) noexcept;  // expected-error {{explicit instantiation of 'operator delete[]' does not refer to a function template, variable template, member function, member class, or static data member}}

// Declare the four allocation/deallocation function templates.
template <class T> void* operator new(size_t, T*);
template <class T> void* operator new[](size_t, T*);
template <class T> void operator delete(void*, T*) noexcept;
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

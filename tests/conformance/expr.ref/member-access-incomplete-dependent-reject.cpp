// [expr.ref]/4, [temp.dep.expr], [temp.res] (WP-4921):
// Member access into an incomplete type remains ill-formed when the pattern
// did not resolve a definition-time found set on the current instantiation:
// - forward-declared non-template class
// - forward-declared other class template specialization
// - current instantiation naming a missing member or a dependent-base member
//   without a preceding using-declaration
// - current instantiation where the using-declaration appears after the access
// - non-current instantiation of the enclosing class template
//@ verify
//@ args: -std=c++20

struct Base {
    long long fn(int) const;
    template<class U> U ft(U) const;
};

// 1. Forward-declared non-template class.
struct Inc; // expected-note {{forward declaration of 'Inc'}}
struct UseInc {
    decltype(((Inc*)nullptr)->fn(1)) z; // expected-error {{member access into incomplete type 'Inc'}}
};

// 2. Forward-declared other class template.
template<class T> struct Other; // expected-note {{template is declared here}}
template<class T>
struct UseOther {
    decltype(((Other<T>*)nullptr)->fn(1)) z; // expected-error {{implicit instantiation of undefined template 'Other<int>'}}
};
UseOther<int> use_other; // expected-note {{in instantiation of template class 'UseOther<int>' requested here}}

// 3. Current instantiation naming a member not declared (dependent base).
template<class T>
struct Missing : T { // expected-note {{definition of 'Missing<Base>' is not complete until the closing '}'}}
    decltype(((Missing*)nullptr)->missing(1)) z; // expected-error {{member access into incomplete type 'Missing<Base>'}}
};
Missing<Base> use_missing; // expected-note {{in instantiation of template class 'Missing<Base>' requested here}}

// 4. Dependent base member with no using-declaration.
template<class M>
struct NoUsing : M { // expected-note {{definition of 'NoUsing<Base>' is not complete until the closing '}'}}
    decltype(((NoUsing*)nullptr)->fn(1)) z; // expected-error {{member access into incomplete type 'NoUsing<Base>'}}
};
NoUsing<Base> use_no_using; // expected-note {{in instantiation of template class 'NoUsing<Base>' requested here}}

// 5. Dependent using-declaration appears AFTER the member access.
template<class M>
struct UsingAfter : M { // expected-note {{definition of 'UsingAfter<Base>' is not complete until the closing '}'}}
    decltype(((UsingAfter*)nullptr)->fn(1)) z; // expected-error {{member access into incomplete type 'UsingAfter<Base>'}}
    using M::fn;
};
UsingAfter<Base> use_using_after; // expected-note {{in instantiation of template class 'UsingAfter<Base>' requested here}}

// 6. Dependent using-declaration for member template appears AFTER the access.
template<class M>
struct TplUsingAfter : M { // expected-note {{definition of 'TplUsingAfter<Base>' is not complete until the closing '}'}}
    decltype(((TplUsingAfter*)nullptr)->template ft<short>(1)) z; // expected-error {{member access into incomplete type 'TplUsingAfter<Base>'}}
    using M::ft;
};
TplUsingAfter<Base> use_tpl_using_after; // expected-note {{in instantiation of template class 'TplUsingAfter<Base>' requested here}}

// 7. Non-current instantiation of the enclosing class template.
struct Base2 {
    char fn(double) const;
};
template<class M, class P>
struct Swapped : M, P { // expected-note {{definition of 'Swapped<Base, Base2>' is not complete until the closing '}'}}
    using M::fn;
    using P::fn;
    decltype(((Swapped<P, M>*)nullptr)->fn(1)) z; // expected-error {{member access into incomplete type 'Swapped<Base, Base2>'}} expected-note {{in instantiation of template class 'Swapped<Base2, Base>' requested here}}
};
Swapped<Base, Base2> use_swapped; // expected-note {{in instantiation of template class 'Swapped<Base, Base2>' requested here}}

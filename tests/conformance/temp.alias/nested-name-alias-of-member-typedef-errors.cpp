// [expr.prim.id.qual]/1, [temp.inst]/2: the class an alias template
// specialization names through a member typedef is completed before lookup
// into it: a missing member is diagnosed in that class, and an undefined
// class template specialization cannot be instantiated.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:21 error "no member named 'value' in 'NoValue'"
//@ diag: 17:9 error "implicit instantiation of undefined template 'Inc<long>'"
//@ diag: 15:27 note "template is declared here"
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct NoValue {};
template <class U> using SelN = typename Pick<__is_same(U, int), int, NoValue>::type;
int x = SelN<long>::value;
template <class T> struct Inc;
template <class U> using SelI = typename Pick<__is_same(U, int), int, Inc<U>>::type;
int y = SelI<long>::value;

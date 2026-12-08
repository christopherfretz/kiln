// [temp.inst], [dcl.decl]: diagnostic locations and error counts for dependent
// names in shared declarators, member-pointer declarator groups, expression
// holes (array bounds, 2-D array bounds, noexcept expressions, declarator
// attributes), and macro-spelled declarations match clang 19/22 (WP-4477).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 83:27 error "'X' is a private member of 'Priv'"
//@ diag: 120:9 note "in instantiation of template class 'V<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 83:48 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 88:49 error "'X' is a private member of 'Priv'"
//@ diag: 121:9 note "in instantiation of template class 'U<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 88:32 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 93:5 error "'X' is a private member of 'Priv'"
//@ diag: 71:24 note "expanded from macro 'TY'"
//@ diag: 122:9 note "in instantiation of template class 'M<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 94:5 error "'X' is a private member of 'Priv'"
//@ diag: 71:24 note "expanded from macro 'TY'"
//@ diag: 78:12 note "declared private here"
//@ diag: 99:22 error "'X' is a private member of 'Priv'"
//@ diag: 123:10 note "in instantiation of template class 'SM<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 99:47 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 99:22 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 99:74 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 104:26 error "'X' is a private member of 'Priv'"
//@ diag: 124:15 note "in instantiation of template class 'MpGroup<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 104:57 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 105:47 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 105:26 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 105:88 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 105:67 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 110:27 error "'X' is a private member of 'Priv'"
//@ diag: 125:24 note "in instantiation of template class 'NoexceptAndArr2D<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 110:81 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 110:58 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 111:72 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 111:55 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 111:32 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 112:49 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 112:32 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 117:17 error "'X' is a private member of 'Priv'"
//@ diag: 126:16 note "in instantiation of template class 'AttrHole<Priv>' requested here"
//@ diag: 78:12 note "declared private here"
//@ diag: 117:77 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
//@ diag: 117:58 error "'X' is a private member of 'Priv'"
//@ diag: 78:12 note "declared private here"
#define TY typename T::X
#define PASS(x) x

template <class> struct Fn {};

struct Priv {
private:
    struct X {};
};

template <class T>
struct V {
    void (*g)(typename T::X), (*h)(typename T::X);
};

template <class T>
struct U {
    int (*p[sizeof(typename T::X)])(typename T::X);
};

template <class T>
struct M {
    TY a;
    TY b;
};

template <class T>
struct SM {
    PASS(typename T::X) (*g)(PASS(typename T::X)), (*h)(PASS(typename T::X));
};

template <class T>
struct MpGroup {
    void (Fn<typename T::X>::*mp)(int), (Fn<typename T::X>::*mq)(int);
    void (Fn<typename T::X>::*gp)(typename T::X), (Fn<typename T::X>::*gq)(typename T::X);
};

template <class T>
struct NoexceptAndArr2D {
    auto (*f)(typename T::X) noexcept(sizeof(typename T::X) > 0) -> typename T::X;
    int (*a[sizeof(typename T::X)][sizeof(typename T::X)])(typename T::X),
        (*b[sizeof(typename T::X)])(typename T::X);
};

template <class T>
struct AttrHole {
    typename T::X (*a [[gnu::aligned(alignof(typename T::X))]])(typename T::X);
};

V<Priv> v;
U<Priv> u;
M<Priv> m;
SM<Priv> sm;
MpGroup<Priv> mp;
NoexceptAndArr2D<Priv> na;
AttrHole<Priv> ah;

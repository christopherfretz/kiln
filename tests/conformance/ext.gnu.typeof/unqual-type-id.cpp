// WP-3934 (spec/parse.md): `__typeof_unqual__(type)` is accepted consistently
// as a type-id / decl-specifier in every disambiguated context (template
// arguments, function parameter lists, sizeof, alignof, C-style casts,
// parenthesized new-type-id) as well as unambiguous type-id contexts.
// clang 19/22 accept `__typeof_unqual__(const int)` in `using`, `typedef`,
// `static_cast`, `new T`, `catch`, and `requires`, but omit it from the C++
// type-id disambiguator (rejecting template args, parameter lists, sizeof,
// alignof, C casts, and `new (...)`). Kiln accepts all of them consistently
// and lowers them identically to the unqualified type.
//@ expect: run
//@ oracle: none
//@ skip(clang): clang 19/22 omit __typeof_unqual from C++ type-id disambiguation (reject template args, params, sizeof, alignof, C casts, new (...)) while accepting using/static_cast/new/catch; kiln accepts it consistently (WP-3934)

template<class T> int v = 0;
int x = sizeof(decltype(v<__typeof_unqual__(const int)>));
void p(__typeof_unqual__(const int));

// Definition with `int` must match the declaration `void p(__typeof_unqual__(const int))`.
static int seen_p = 0;
void p(int a) { seen_p = a; }

template<class T> struct Box { static constexpr int id = 1; };
template<> struct Box<__typeof_unqual__(const volatile int)> { static constexpr int id = 2; };

static_assert(__is_same(__typeof_unqual__(const volatile int), int));
static_assert(__is_same(__typeof_unqual__(_Atomic int), int));
static_assert(__is_same(decltype(v<__typeof_unqual__(const int)>), int));
static_assert(__is_same(Box<__typeof_unqual__(const int)>, Box<int>));
static_assert(Box<int>::id == 2);
static_assert(Box<__typeof_unqual__(const int)>::id == 2);
static_assert(sizeof(__typeof_unqual__(const volatile int)) == sizeof(int));
static_assert(alignof(__typeof_unqual__(const int)) == alignof(int));

template<class T>
concept HasUnqualParam = requires(__typeof_unqual__(const T) a) { a + 1; };
static_assert(HasUnqualParam<int>);

template<class T>
auto dep_param(__typeof_unqual__(const T) a) -> __typeof_unqual__(const T) {
    return a + 1;
}

template<class T>
int dep_var_ref() {
    return v<__typeof_unqual__(const T)>;
}

int main() {
    // Specialization identity: `v<__typeof_unqual__(const int)>` and `v<int>`
    // must be the exact same variable specialization (same address & symbol).
    if (&v<__typeof_unqual__(const int)> != &v<int>) return 1;
    v<__typeof_unqual__(const int)> = 41;
    if (v<int> != 41) return 2;
    if (dep_var_ref<int>() != 41) return 3;
    if (x != static_cast<int>(sizeof(int))) return 4;

    p(77);
    if (seen_p != 77) return 5;

    // C-style cast and static_cast.
    int c1 = (__typeof_unqual__(const int))12.5;
    int c2 = static_cast<__typeof_unqual__(const int)>(30.5);
    if (c1 + c2 != 42) return 6;

    // `new` both bare and parenthesized.
    int* n1 = new __typeof_unqual__(const int)(10);
    int* n2 = new (__typeof_unqual__(const int))(20);
    int sum = *n1 + *n2;
    delete n1;
    delete n2;
    if (sum != 30) return 7;

    if (dep_param<int>(9) != 10) return 8;

    return 0;
}

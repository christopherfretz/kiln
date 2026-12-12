// [conv.mem]/2, [temp.inst]/2: a pointer to member of a base converts to
// a pointer to member of a derived class. Whether the TO class is derived
// depends on its completeness, so a class template specialization is
// instantiated to decide (clang `IsMemberPointerConversion`'s
// `IsDerivedFrom`), whether it was instantiated before or not (WP-5056;
// both used to fail on first use). The pointer conversion to a base
// ([conv.ptr]/3) behaves the same. As clang 19 and 22.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};

// First use.
static_assert(__is_convertible(int Meta::*, int D<unsigned short>::*), "");
int D<int>::*q = &Meta::d;
char t(int D<long>::*);
int t(...);
static_assert(sizeof(t(&Meta::d)) == 1, "");
D<char> *pc();
Meta *p = pc();

// Instantiated before.
typedef char force[sizeof(D<short>) + sizeof(D<unsigned>) + sizeof(D<bool>)];
static_assert(__is_convertible(int Meta::*, int D<short>::*), "");
int D<unsigned>::*q2 = &Meta::d;
D<bool> *pb();
Meta *p2 = pb();

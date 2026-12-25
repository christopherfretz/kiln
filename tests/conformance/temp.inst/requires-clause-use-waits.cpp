// [temp.inst]/5, [temp.constr.atomic]/3: a function named in a requires-clause
// is instantiated where the constraint is checked, not where the template is
// defined, also if its name depends on no template parameter.
//@ std: c++20
//@ expect: compile-ok
template<class T> constexpr int bad() { static_assert(sizeof(T) == 100); return 0; }
template<class T> struct S {
    int a = 0;
    constexpr S(int) { static_assert(sizeof(T) == 100); }
    constexpr ~S() { static_assert(sizeof(T) == 100); }
    constexpr operator int() const { static_assert(sizeof(T) == 100); return 0; }
    static constexpr int f() { static_assert(sizeof(T) == 100); return 0; }
};

template<class T> requires (bad<int>() == 0) struct Class;
template<class T> requires (bad<int>() == 0) int variable = 1;
template<class T> requires (bad<int>() == 0) using Alias = T;
template<class T> requires (bad<int>() == 0) void function(T) {}
template<class T> void trailing(T) requires (bad<int>() == 0) {}
template<class T> requires (sizeof(T) == 1) && (bad<int>() == 0) void second(T) {}

auto head = []<class T> requires (bad<int>() == 0) (T) {};
auto after = [](auto) requires (bad<int>() == 0) {};

template<class T> struct Partial {};
template<class T> requires (bad<int>() == 0) struct Partial<T*> {};
template<class T> int partial = 1;
template<class T> requires (bad<int>() == 0) int partial<T*> = 2;

template<template<class T> requires (bad<int>() == 0) class C> void parameter() {}

template<class T> struct Guide { Guide(T); };
template<class T> requires (bad<int>() == 0) Guide(T) -> Guide<T>;

struct Members {
    template<class T> requires (bad<int>() == 0) Members(T) {}
    template<class T> requires (bad<int>() == 0) static int member;
};
template<class T> struct Dependent {
    void trailing() requires (bad<int>() == 0) {}
    template<class U> requires (bad<int>() == 0) void function(U) {}
    template<class U> requires (bad<int>() == 0) struct Class {};
};

template<class T> requires (S<int>(1).a == 0) void constructor(T) {}
template<class T> requires (int(S<int>(1)) == 0) void conversion(T) {}
template<class T> requires (S<int>::f() == 0) void static_member(T) {}
template<class T> requires (&bad<int> != nullptr) void address(T) {}

// Neither do these specializations check a constraint.
Partial<int> object;
int other = partial<int>;

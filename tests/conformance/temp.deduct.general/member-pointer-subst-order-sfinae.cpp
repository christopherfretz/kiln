// [temp.deduct.general]/8: substituting a member-pointer type substitutes
// the pointee before the class qualifier (clang TransformMemberPointerType),
// so a SFINAE failure in the pointee prevents instantiating a hard-error
// class qualifier (WP-4477).
//@ expect: compile-ok
template <class T>
struct Hard {
    static_assert(sizeof(T) == 0, "hard");
    struct C {};
};

template <class T>
constexpr int f(void (Hard<T>::C::*)(typename T::missing)) {
    return 1;
}

template <class T>
constexpr int f(...) {
    return 2;
}

static_assert(f<int>(nullptr) == 2);

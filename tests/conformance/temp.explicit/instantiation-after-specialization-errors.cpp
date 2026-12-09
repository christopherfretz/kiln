// [temp.explicit]/4, [temp.explicit]/12, [except.spec]/5: explicit
// instantiation of a non-instantiation (non-template class member or explicit
// class template specialization member) remains ill-formed, and a mismatched
// exception specification on an explicit instantiation after an explicit
// specialization is still diagnosed before ignoring the directive. WP-4870.
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 45:17 error "explicit instantiation refers to static data member 'B::x' that is not an instantiation"
//@ diag: 44:8 note "explicit instantiation refers here"
//@ diag: 46:13 error "explicit instantiation refers to member function 'B::B' that is not an instantiation"
//@ diag: 39:5 note "explicit instantiation refers here"
//@ diag: 47:16 error "explicit instantiation refers to member function 'B::operator=' that is not an instantiation"
//@ diag: 40:8 note "explicit instantiation refers here"
//@ diag: 48:13 error "explicit instantiation refers to member function 'B::operator int' that is not an instantiation"
//@ diag: 41:5 note "explicit instantiation refers here"
//@ diag: 49:13 error "explicit instantiation refers to member function 'B::~B' that is not an instantiation"
//@ diag: 42:5 note "explicit instantiation refers here"
//@ diag: 66:22 error "explicit instantiation refers to static data member 'C<int>::x' that is not an instantiation"
//@ diag: 65:13 note "explicit instantiation refers here"
//@ diag: 67:18 error "explicit instantiation refers to member function 'C<int>::C' that is not an instantiation"
//@ diag: 60:5 note "explicit instantiation refers here"
//@ diag: 68:26 error "explicit instantiation refers to member function 'C<int>::operator=' that is not an instantiation"
//@ diag: 61:8 note "explicit instantiation refers here"
//@ diag: 69:18 error "explicit instantiation refers to member function 'C<int>::operator int' that is not an instantiation"
//@ diag: 62:5 note "explicit instantiation refers here"
//@ diag: 70:18 error "explicit instantiation refers to member function 'C<int>::~C' that is not an instantiation"
//@ diag: 63:5 note "explicit instantiation refers here"
//@ diag: 78:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 76:27 note "explicit instantiation refers here"
//@ diag: 79:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 77:41 note "explicit instantiation refers here"
//@ diag: 80:17 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 76:27 note "explicit instantiation refers here"

struct B {
    static int x;
    B(int) {}
    B& operator=(int) { return *this; }
    operator int() { return 0; }
    ~B() {}
};
int B::x = 1;
template int B::x;
template B::B(int);
template B& B::operator=(int);
template B::operator int();
template B::~B();

template <class T> struct C {
    static int x;
    C(int) {}
    C& operator=(int) { return *this; }
    operator int() { return 0; }
    ~C() {}
};
template <> struct C<int> {
    static int x;
    C(int) {}
    C& operator=(int) { return *this; }
    operator int() { return 0; }
    ~C() {}
};
int C<int>::x = 5;
template int C<int>::x;
template C<int>::C(int);
template C<int>& C<int>::operator=(int);
template C<int>::operator int();
template C<int>::~C();

template <class T> struct ExcSpec {
    ExcSpec(int) noexcept {}
    ExcSpec& operator=(int) noexcept { return *this; }
};
template <> ExcSpec<int>::ExcSpec(int) noexcept {}
template <> ExcSpec<int>& ExcSpec<int>::operator=(int) noexcept { return *this; }
template ExcSpec<int>::ExcSpec(int) noexcept(false);
template ExcSpec<int>& ExcSpec<int>::operator=(int) noexcept(false);
extern template ExcSpec<int>::ExcSpec(int) noexcept(false);

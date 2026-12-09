// [temp.explicit]/4, [temp.deduct.decl], [except.spec]/5: an explicit
// instantiation without an explicit template-argument-list matches a
// non-template member of the nominated class before considering member
// function templates. When the matched member is not an instantiation of a
// member of a class template (a member of a non-template class, an explicit
// class template specialization, or an implicitly declared special member),
// the explicit instantiation is ill-formed (`explicit instantiation refers to
// {member function|static data member} '...' that is not an instantiation`,
// noting the latest declaration), after checking any mismatched exception
// specification. WP-4858.
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 93:16 error "explicit instantiation refers to member function 'B::operator=' that is not an instantiation"
//@ diag: 77:8 note "explicit instantiation refers here"
//@ diag: 94:23 error "explicit instantiation refers to member function 'B::operator=' that is not an instantiation"
//@ diag: 77:8 note "explicit instantiation refers here"
//@ diag: 95:13 error "explicit instantiation refers to member function 'B::B' that is not an instantiation"
//@ diag: 79:5 note "explicit instantiation refers here"
//@ diag: 96:13 error "explicit instantiation refers to member function 'B::~B' that is not an instantiation"
//@ diag: 81:5 note "explicit instantiation refers here"
//@ diag: 97:13 error "explicit instantiation refers to member function 'B::operator int' that is not an instantiation"
//@ diag: 82:5 note "explicit instantiation refers here"
//@ diag: 98:18 error "explicit instantiation refers to member function 'B::f' that is not an instantiation"
//@ diag: 84:10 note "explicit instantiation refers here"
//@ diag: 99:18 error "explicit instantiation refers to member function 'B::sf' that is not an instantiation"
//@ diag: 86:17 note "explicit instantiation refers here"
//@ diag: 100:15 error "explicit instantiation refers to member function 'B::operator+' that is not an instantiation"
//@ diag: 88:7 note "explicit instantiation refers here"
//@ diag: 101:17 error "explicit instantiation refers to member function 'B::operator()' that is not an instantiation"
//@ diag: 90:9 note "explicit instantiation refers here"
//@ diag: 108:18 error "explicit instantiation refers to member function 'B2::operator=' that is not an instantiation"
//@ diag: 107:9 note "explicit instantiation refers here"
//@ diag: 112:17 error "explicit instantiation refers to static data member 'S::x' that is not an instantiation"
//@ diag: 111:8 note "explicit instantiation refers here"
//@ diag: 113:24 error "explicit instantiation refers to static data member 'S::x' that is not an instantiation"
//@ diag: 111:8 note "explicit instantiation refers here"
//@ diag: 126:22 error "explicit instantiation refers to member function 'N::NB::f' that is not an instantiation"
//@ diag: 117:10 note "explicit instantiation refers here"
//@ diag: 127:24 error "explicit instantiation refers to member function 'N::NB::operator=' that is not an instantiation"
//@ diag: 118:9 note "explicit instantiation refers here"
//@ diag: 128:17 error "explicit instantiation refers to member function 'N::NB::NB' that is not an instantiation"
//@ diag: 119:5 note "explicit instantiation refers here"
//@ diag: 129:17 error "explicit instantiation refers to member function 'N::NB::~NB' that is not an instantiation"
//@ diag: 120:5 note "explicit instantiation refers here"
//@ diag: 130:17 error "explicit instantiation refers to member function 'N::NB::operator int' that is not an instantiation"
//@ diag: 121:5 note "explicit instantiation refers here"
//@ diag: 131:21 error "explicit instantiation refers to static data member 'N::NB::x' that is not an instantiation"
//@ diag: 124:9 note "explicit instantiation refers here"
//@ diag: 134:16 error "explicit instantiation refers to member function 'ImpB::ImpB' that is not an instantiation"
//@ diag: 133:8 note "explicit instantiation refers here"
//@ diag: 135:16 error "explicit instantiation refers to member function 'ImpB::~ImpB' that is not an instantiation"
//@ diag: 133:8 note "explicit instantiation refers here"
//@ diag: 136:22 error "explicit instantiation refers to member function 'ImpB::operator=' that is not an instantiation"
//@ diag: 133:8 note "explicit instantiation refers here"
//@ diag: 141:21 error "explicit instantiation refers to member function 'ImpC<int>::ImpC' that is not an instantiation"
//@ diag: 138:27 note "explicit instantiation refers here"
//@ diag: 142:21 error "explicit instantiation refers to member function 'ImpC<int>::~ImpC' that is not an instantiation"
//@ diag: 138:27 note "explicit instantiation refers here"
//@ diag: 143:32 error "explicit instantiation refers to member function 'ImpC<int>::operator=' that is not an instantiation"
//@ diag: 138:27 note "explicit instantiation refers here"
//@ diag: 154:24 error "explicit instantiation refers to member function 'ES<int>::f' that is not an instantiation"
//@ diag: 147:10 note "explicit instantiation refers here"
//@ diag: 155:28 error "explicit instantiation refers to member function 'ES<int>::operator=' that is not an instantiation"
//@ diag: 149:9 note "explicit instantiation refers here"
//@ diag: 156:23 error "explicit instantiation refers to static data member 'ES<int>::x' that is not an instantiation"
//@ diag: 153:14 note "explicit instantiation refers here"
//@ diag: 166:34 error "explicit instantiation refers to member function 'Outer<int>::Inner::f' that is not an instantiation"
//@ diag: 163:14 note "explicit instantiation refers here"
//@ diag: 174:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 169:10 note "explicit instantiation refers here"
//@ diag: 175:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 171:10 note "explicit instantiation refers here"

struct B {
    B& operator=(int) { return *this; }
    template <class T> B& operator=(T) { return *this; }
    B(int) {}
    template <class T> B(T) {}
    ~B() {}
    operator int() { return 0; }
    template <class T> operator T() { return T(); }
    void f(int) {}
    template <class T> void f(T) {}
    static void sf(int) {}
    template <class T> static void sf(T) {}
    B operator+(int) { return *this; }
    template <class T> B operator+(T) { return *this; }
    int operator()(int) { return 0; }
    template <class T> int operator()(T) { return 1; }
};
template B& B::operator=(int);
extern template B& B::operator=(int);
template B::B(int);
template B::~B();
template B::operator int();
template void B::f(int);
template void B::sf(int);
template B B::operator+(int);
template int B::operator()(int);

// Out-of-line defined non-template member: note points to the latest definition.
struct B2 {
    B2& operator=(int);
};
B2& B2::operator=(int) { return *this; }
template B2& B2::operator=(int);

struct S { static int x; };
int S::x = 0;
template int S::x;
extern template int S::x;

namespace N {
struct NB {
    void f(int) {}
    NB& operator=(int) { return *this; }
    NB(int) {}
    ~NB() {}
    operator int() { return 0; }
    static int x;
};
int NB::x = 0;
}
template void N::NB::f(int);
template N::NB& N::NB::operator=(int);
template N::NB::NB(int);
template N::NB::~NB();
template N::NB::operator int();
template int N::NB::x;

struct ImpB {};
template ImpB::ImpB();
template ImpB::~ImpB();
template ImpB& ImpB::operator=(const ImpB&);

template <class T> struct ImpC {
    template <class U> ImpC& operator=(const U&) { return *this; }
};
template ImpC<int>::ImpC();
template ImpC<int>::~ImpC();
template ImpC<int>& ImpC<int>::operator=(const ImpC<int>&);

template <class U> struct ES {};
template <> struct ES<int> {
    void f(int) {}
    template <class T> void f(T) {}
    ES& operator=(int) { return *this; }
    template <class T> ES& operator=(T) { return *this; }
    static int x;
};
int ES<int>::x = 0;
template void ES<int>::f(int);
template ES<int>& ES<int>::operator=(int);
template int ES<int>::x;

template <class U> struct Outer {
    struct Inner { void f(int) {} };
};
template <> struct Outer<int> {
    struct Inner {
        void f(int) {}
    };
};
template void Outer<int>::Inner::f(int);

struct Exc {
    void f(int) noexcept {}
    template <class T> void f(T) noexcept(false) {}
    Exc& operator=(int) noexcept { return *this; }
    template <class T> Exc& operator=(T) noexcept(false) { return *this; }
};
template void Exc::f(int) noexcept(false);
template Exc& Exc::operator=(int) noexcept(false);

// [temp.explicit]/4, [temp.deduct.decl]: valid explicit instantiations when
// non-template and template members coexist: explicit template-argument lists
// (including empty `<>`), non-matching non-template overloads (by parameter
// type, cv-qualification, or inherited via using-declaration), non-template
// members of implicit class template specializations (and nested/partial
// specializations), free function templates alongside non-template overloads,
// and `template<>` explicit specializations. WP-4858.
//@ expect: run
//@ std: c++20

static int hits = 0;

struct B {
    int val = 0;
    B() = default;
    B(int v) : val(v + 10) {}
    template <class T> B(T v) : val(static_cast<int>(v) + 20) {}

    B& operator=(int v) { val = v + 100; return *this; }
    template <class T> B& operator=(T v) { val = static_cast<int>(v) + 200; return *this; }

    operator int() { return val + 1; }
    template <class T> operator T() { return static_cast<T>(val + 2); }

    void f(int v) { val = v + 300; }
    template <class T> void f(T v) { val = static_cast<int>(v) + 400; }

    void cv_fn(int) const { hits += 1; }
    template <class T> void cv_fn(T) { hits += 10; }

    B operator+(int v) { B r; r.val = val + v + 1; return r; }
    template <class T> B operator+(T v) { B r; r.val = val + static_cast<int>(v) + 2; return r; }
};

struct B2 {
    int val = 0;
    B2& operator=(int v) { val = v + 100; return *this; }
    template <class U, class T> B2& operator=(T v) {
        val = static_cast<int>(v) + static_cast<int>(sizeof(U)) * 1000;
        return *this;
    }
};

// Explicit template-argument list (including empty `<>`) instantiates the template.
template B& B::operator=<int>(int);
template B& B::operator=<>(long);
template B2& B2::operator=<short>(int);
template void B::f<int>(int);
template void B::f<>(long);
template B B::operator+<int>(int);

// No non-template member matches -> template specialization deduced and instantiated.
template B& B::operator=(double);
template B::B(double);
template B::operator double();
template void B::f(double);
template B B::operator+(double);
template void B::cv_fn(int);

// Inherited non-template member via using-declaration does not block template instantiation.
struct Base {
    void u(int) { hits += 100; }
};
struct Derived : Base {
    using Base::u;
    template <class T> void u(T) { hits += 1000; }
};
template void Derived::u(int);

// Non-template members of a class template specialization ARE instantiation targets.
template <class U>
struct C {
    int val = 0;
    C() = default;
    C(int v) : val(v + 5) {}
    template <class T> C(T v) : val(static_cast<int>(v) + 6) {}
    ~C() { hits += 1; }

    C& operator=(int v) { val = v + 50; return *this; }
    template <class T> C& operator=(T v) { val = static_cast<int>(v) + 60; return *this; }

    operator int() { return val + 7; }
    template <class T> operator T() { return static_cast<T>(val + 8); }

    void f(int v) { val = v + 70; }
    template <class T> void f(T v) { val = static_cast<int>(v) + 80; }
};

template C<int>::C(int);
template C<int>::~C();
template C<int>& C<int>::operator=(int);
template C<int>& C<int>::operator=<int>(int);
template C<int>& C<int>::operator=(double);
template C<int>::operator int();
template void C<int>::f(int);
template void C<int>::f<int>(int);

// Member of a nested class inside a class template.
template <class U>
struct Outer {
    struct Inner {
        int val = 0;
        Inner& operator=(int v) { val = v + 9; return *this; }
        template <class T> Inner& operator=(T v) { val = static_cast<int>(v) + 90; return *this; }
    };
};
template Outer<int>::Inner& Outer<int>::Inner::operator=(int);

// Partial specialization of a class template.
template <class U> struct P {};
template <class U> struct P<U*> {
    int val = 0;
    void f(int v) { val = v + 3; }
    P& operator=(int v) { val = v + 4; return *this; }
    template <class T> void f(T v) { val = static_cast<int>(v) + 30; }
    template <class T> P& operator=(T v) { val = static_cast<int>(v) + 40; return *this; }
};
template void P<int*>::f(int);
template P<int*>& P<int*>::operator=(int);

// Free functions: non-template overload does not block instantiating the function template.
int free_fn(int v) { return v + 1; }
template <class T> int free_fn(T v) { return static_cast<int>(v) + 2; }
template int free_fn(int);

// Explicit specializations (`template<>`) continue to work alongside.
template <class U>
struct Spec {
    int val = 0;
    void f(int v) { val = v; }
    template <class T> void g(T v) { val = static_cast<int>(v); }
};
template <> void Spec<int>::f(int v) { val = v + 500; }
template <> template <> void Spec<int>::g<int>(int v) { val = v + 600; }

int main() {
    B b;
    b = 5;
    if (b.val != 105) return 1;
    b.operator=<int>(5);
    if (b.val != 205) return 2;
    B2 bx;
    bx.operator=<short>(5);
    if (bx.val != 5 + static_cast<int>(sizeof(short)) * 1000) return 3;
    b = 3.0;
    if (b.val != 203) return 4;

    B b2(4.0);
    if (b2.val != 24) return 5;
    if (static_cast<double>(b2) != 26.0) return 6;

    b.f(1);
    if (b.val != 301) return 7;
    b.f<int>(1);
    if (b.val != 401) return 8;
    b.f(2.0);
    if (b.val != 402) return 9;

    B b3 = b.operator+<int>(10);
    if (b3.val != 414) return 10;

    b.cv_fn(0);
    if (hits != 10) return 11;

    Derived d;
    d.u<int>(0);
    if (hits != 1010) return 12;

    {
        C<int> c(10);
        if (c.val != 15) return 13;
        c = 1;
        if (c.val != 51) return 14;
        c.operator=<int>(1);
        if (c.val != 61) return 15;
        if (static_cast<int>(c) != 68) return 16;
        c.f(2);
        if (c.val != 72) return 17;
        c.f<int>(2);
        if (c.val != 82) return 18;
    }
    if (hits != 1011) return 19;

    Outer<int>::Inner in;
    in = 1;
    if (in.val != 10) return 20;

    P<int*> p;
    p.f(1);
    if (p.val != 4) return 21;
    p = 2;
    if (p.val != 6) return 22;

    if (free_fn(10) != 11) return 23;
    if (free_fn<int>(10) != 12) return 24;

    Spec<int> sp;
    sp.f(1);
    if (sp.val != 501) return 25;
    sp.g<int>(2);
    if (sp.val != 602) return 26;

    return 0;
}

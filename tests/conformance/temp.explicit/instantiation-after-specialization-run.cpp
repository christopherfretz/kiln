// [temp.explicit]/12: an explicit instantiation after an explicit
// specialization of the same static data member, static data member template,
// special member function, ordinary member function, non-member function
// template, or variable template has no effect: codegen keeps a single
// definition with the explicit specialization's value/body and runs dynamic
// initializers once, while other template arguments still instantiate the
// primary template. WP-4870.
//@ expect: run
//@ std: c++20

int dtor_sum = 0;
int dyn_count = 0;
int next_dyn() { return 100 + (++dyn_count); }

template <class T> struct A {
    int val;
    static int x;
    static int dyn_x;
    A(int v) : val(v) {}
    A& operator=(int v) { val = v; return *this; }
    operator int() const { return val; }
    ~A() { dtor_sum += 1; }
    int mf() { return 1; }
    template <class U> static int mvt;
    template <class U> A& operator=(U u) { val = static_cast<int>(u); return *this; }
    template <class U> int mt(U) { return 1; }
};
template <class T> int A<T>::x = 0;
template <class T> int A<T>::dyn_x = 0;
template <class T> template <class U> int A<T>::mvt = 0;

template <> int A<int>::x = 5;
template <> int A<int>::dyn_x = next_dyn();
template <> A<int>::A(int v) : val(v + 10) {}
template <> A<int>& A<int>::operator=(int v) { val = v + 20; return *this; }
template <> A<int>::operator int() const { return val + 30; }
template <> A<int>::~A() { dtor_sum += 100; }
template <> int A<int>::mf() { return 50; }
template <> template <> int A<int>::mvt<char> = 55;
template <> template <> A<int>& A<int>::operator=<double>(double d) {
    val = static_cast<int>(d) + 40;
    return *this;
}
template <> template <> int A<int>::mt<char>(char) { return 60; }

// Explicit instantiation definitions after explicit specializations: no effect.
template int A<int>::x;
template int A<int>::dyn_x;
template A<int>::A(int);
template A<int>& A<int>::operator=(int);
template A<int>::operator int() const;
template A<int>::~A();
template int A<int>::mf();
template int A<int>::mvt<char>;
template A<int>& A<int>::operator=<double>(double);
template int A<int>::mt<char>(char);

// Explicit instantiation declarations after explicit specializations: no effect.
extern template int A<int>::x;
extern template A<int>::A(int);
extern template A<int>& A<int>::operator=(int);
extern template A<int>::operator int() const;
extern template A<int>::~A();

struct S {
    template <class U> static int y;
};
template <class U> int S::y = 0;
template <> int S::y<int> = 77;
template int S::y<int>;

template <class T> int fn(T) { return 0; }
template <> int fn<int>(int n) { return n + 5; }
template int fn<int>(int);
template int fn(int);

template <class T> int vt = 0;
template <> int vt<int> = 88;
template int vt<int>;

template <class T> int vt_dyn = 0;
template <> int vt_dyn<int> = next_dyn();
template int vt_dyn<int>;

int main() {
    if (A<int>::x != 5) return 1;
    if (A<int>::dyn_x != 101) return 2;
    if (A<int>::mvt<char> != 55) return 3;
    if (S::y<int> != 77) return 4;
    if (fn<int>(10) != 15) return 5;
    if (vt<int> != 88) return 6;
    if (vt_dyn<int> != 102) return 7;
    if (dyn_count != 2) return 8;
    {
        A<int> a(7);
        if (a.val != 17) return 9;
        a = 3;
        if (a.val != 23) return 10;
        if (static_cast<int>(a) != 53) return 11;
        a.operator=<double>(4.0);
        if (a.val != 44) return 12;
        if (a.mf() != 50) return 13;
        if (a.mt<char>('a') != 60) return 14;
    }
    if (dtor_sum != 100) return 15;
    // Primary templates still instantiate normally for other arguments.
    if (A<double>::x != 0) return 16;
    if (fn<double>(1.0) != 0) return 17;
    if (vt<double> != 0) return 18;
    return 0;
}

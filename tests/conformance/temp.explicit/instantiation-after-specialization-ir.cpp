// [temp.explicit]/12: explicit instantiations after explicit specializations
// emit a single definition with the specialization's initializer/body (and
// declaration-only explicit specializations remain external declarations).
// WP-4870.
//@ requires: clang>=22
//@ expect: ir
//@ std: c++20

template <class T> struct A {
    static int x;
    static int decl_only;
    A(int v) : val(v) {}
    A& operator=(int v) { val = v; return *this; }
    operator int() const { return val; }
    ~A() {}
    int val;
};
template <class T> int A<T>::x = 0;
template <class T> int A<T>::decl_only = 0;

template <> int A<int>::x = 5;
template <> int A<int>::decl_only;
template <> A<int>::A(int v) : val(v + 10) {}
template <> A<int>& A<int>::operator=(int v) { val = v + 20; return *this; }
template <> A<int>::operator int() const { return val + 30; }
template <> A<int>::~A() {}

template int A<int>::x;
template int A<int>::decl_only;
template A<int>::A(int);
template A<int>& A<int>::operator=(int);
template A<int>::operator int() const;
template A<int>::~A();

template <class T> int vt = 0;
template <> int vt<int> = 5;
template int vt<int>;

template <class T> int ext_vt = 0;
template <> extern int ext_vt<int>;
template int ext_vt<int>;

template <class T> int fn(T) { return 0; }
template <> int fn<int>(int) { return 5; }
template int fn<int>(int);

int use() {
    A<int> a(1);
    a = 2;
    return A<int>::x + A<int>::decl_only + vt<int> + ext_vt<int> + fn<int>(0) + static_cast<int>(a);
}

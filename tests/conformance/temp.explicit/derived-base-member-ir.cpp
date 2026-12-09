// [temp.explicit]/3, [temp.explicit]/4, [temp.explicit]/13,
// [class.member.lookup]: explicit instantiations naming members of a base
// class template specialization through a derived class (non-template or
// template derived, deep chain, virtual diamond, non-virtual diamond static
// members, private/protected inheritance, using-declared static data members,
// extern template followed by definition, and late out-of-line definitions)
// instantiate the base specialization's symbols once with weak_odr linkage.
// WP-4871.
//@ expect: ir
//@ std: c++20

template <class T>
struct Bt {
    static int x;
    int v = 0;
    void f(int a) { v += a; }
    int cf(int a) const { return v + a; }
    static int sf(int a) { return a + 1; }
    int operator+(int a) const { return v + a; }
    int operator()(int a) const { return v + a * 2; }
    operator int() const { return v + 3; }
    template <class U>
    void mf(U u) { v += static_cast<int>(u); }
    template <class U>
    static int smf(U u) { return static_cast<int>(u) + 10; }
    template <class U>
    static int vt;
    struct Inner {
        int g() const { return 7; }
    };
};
template <class T> int Bt<T>::x = 42;
template <class T> template <class U> int Bt<T>::vt = 13;

// Non-template derived class naming base class-template members.
struct D : Bt<int> {};
template int D::x;
template void D::f(int);
template int D::cf(int) const;
template int D::sf(int);
template int D::operator+(int) const;
template int D::operator()(int) const;
template D::operator int() const;
template void D::mf<double>(double);
template void D::mf(long);
template int D::smf<int>(int);
template int D::smf(short);
template int D::vt<double>;
template struct D::Inner;

// Derived class template inheriting from a base class template.
template <class T>
struct DT : Bt<T> {};
template int DT<long>::x;
template void DT<long>::f(int);
template int DT<long>::sf(int);
template void DT<long>::mf<int>(int);

// Deep inheritance chain.
struct Chain1 : Bt<short> {};
struct Chain2 : Chain1 {};
template int Chain2::x;
template void Chain2::f(int);

// Virtual base and diamond inheritance (unambiguous).
struct VD1 : virtual Bt<char> {};
struct VD2 : virtual Bt<char> {};
struct Diamond : VD1, VD2 {};
template int Diamond::x;
template void Diamond::f(int);

// Non-virtual diamond: static members and static member templates are unambiguous.
struct NVD1 : Bt<unsigned> {};
struct NVD2 : Bt<unsigned> {};
struct NVD : NVD1, NVD2 {};
template int NVD::x;
template int NVD::sf(int);
template int NVD::smf<int>(int);
template int NVD::smf(long);

// Private/protected base and members ([temp.explicit]/13: no access checking).
template <class T>
struct PrivBt {
private:
    static int px;
    int pf(int a) const { return a + 1; }
    template <class U>
    int pmf(U u) const { return static_cast<int>(u) + 2; }
protected:
    static int py;
    int pg(int a) const { return a + 3; }
};
template <class T> int PrivBt<T>::px = 11;
template <class T> int PrivBt<T>::py = 22;

class PrivD : private PrivBt<int> {};
template int PrivD::px;
template int PrivD::pf(int) const;
template int PrivD::pmf<int>(int) const;
template int PrivD::pmf(double) const;
template int PrivD::py;
template int PrivD::pg(int) const;

// Using-declaration for static data member and member variable template.
template <class T>
struct UsingBt {
    static int ux;
    template <class U>
    static int uv;
};
template <class T> int UsingBt<T>::ux = 33;
template <class T> template <class U> int UsingBt<T>::uv = 44;

struct UsingD : UsingBt<int> {
    using UsingBt<int>::ux;
    using UsingBt<int>::uv;
};
template int UsingD::ux;
template int UsingD::uv<long>;

// extern template via derived class followed by explicit instantiation definition via base.
template <class T>
struct ExtBt {
    static int ex;
    int ef(int a) const { return a + 5; }
};
template <class T> int ExtBt<T>::ex = 55;
struct ExtD : ExtBt<int> {};
extern template int ExtD::ex;
template int ExtBt<int>::ex;
extern template int ExtD::ef(int) const;
template int ExtBt<int>::ef(int) const;

// Late out-of-line definitions provided after explicit instantiation through derived class.
template <class T>
struct LateBt {
    static int lx;
    int lf(int a) const;
};
struct LateD : LateBt<int> {};
template int LateD::lx;
template int LateD::lf(int) const;
template <class T> int LateBt<T>::lx = 77;
template <class T> int LateBt<T>::lf(int a) const { return a + 9; }

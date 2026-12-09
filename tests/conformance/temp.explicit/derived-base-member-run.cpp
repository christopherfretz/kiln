// [temp.explicit]/3, [temp.explicit]/4, [temp.explicit]/13,
// [class.member.lookup]: runtime verification for explicit instantiations of
// base class-template members named through derived classes (direct, template
// derived, deep chain, virtual diamond, non-virtual diamond static members,
// private base/members, using-declared static data members, constrained
// overloads, and late out-of-line definitions). WP-4871.
//@ expect: run
//@ std: c++20

template <class T>
struct Bt {
    static int x;
    int v = 10;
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

template <class T>
struct DT : Bt<T> {};
template int DT<long>::x;
template void DT<long>::f(int);
template int DT<long>::sf(int);
template void DT<long>::mf<int>(int);

struct Chain1 : Bt<short> {};
struct Chain2 : Chain1 {};
template int Chain2::x;
template void Chain2::f(int);

struct VD1 : virtual Bt<char> {};
struct VD2 : virtual Bt<char> {};
struct Diamond : VD1, VD2 {};
template int Diamond::x;
template void Diamond::f(int);

struct NVD1 : Bt<unsigned> {};
struct NVD2 : Bt<unsigned> {};
struct NVD : NVD1, NVD2 {};
template int NVD::x;
template int NVD::sf(int);
template int NVD::smf<int>(int);

template <class T>
struct PrivBt {
private:
    static int px;
    int pf(int a) const { return a + 1; }
    template <class U>
    int pmf(U u) const { return static_cast<int>(u) + 2; }
    friend int call_priv();
protected:
    static int py;
    int pg(int a) const { return a + 3; }
};
template <class T> int PrivBt<T>::px = 11;
template <class T> int PrivBt<T>::py = 22;

class PrivD : private PrivBt<int> {
    friend int call_priv();
};
template int PrivD::px;
template int PrivD::pf(int) const;
template int PrivD::pmf<int>(int) const;
template int PrivD::pmf(double) const;
template int PrivD::py;
template int PrivD::pg(int) const;

int call_priv() {
    PrivD d;
    return PrivD::px + PrivD::py + d.pf(4) + d.pg(5) + d.pmf<int>(6) + d.pmf(7.0);
}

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

template <class T>
struct ConstrBt {
    int g() const requires (sizeof(T) > 100) { return 1; }
    int g() const requires (sizeof(T) <= 100) { return 2; }
};
struct ConstrD : ConstrBt<int> {};
template int ConstrD::g() const;

int main() {
    D d;
    d.f(5);
    if (d.v != 15) return 1;
    if (d.cf(2) != 17) return 2;
    if (D::x != 42 || &D::x != &Bt<int>::x) return 3;
    if (D::sf(4) != 5) return 4;
    if ((d + 3) != 18) return 5;
    if (d(4) != 23) return 6;
    if (static_cast<int>(d) != 18) return 7;
    d.mf<double>(3.0);
    d.mf(2L);
    if (d.v != 20) return 8;
    if (D::smf<int>(5) != 15 || D::smf(static_cast<short>(6)) != 16) return 9;
    if (D::vt<double> != 13 || &D::vt<double> != &Bt<int>::vt<double>) return 10;
    D::Inner in;
    if (in.g() != 7) return 11;

    DT<long> dt;
    dt.f(1);
    dt.mf<int>(2);
    if (dt.v != 13 || DT<long>::x != 42 || DT<long>::sf(3) != 4) return 12;

    Chain2 c2;
    c2.f(6);
    if (c2.v != 16 || Chain2::x != 42) return 13;

    Diamond dm;
    dm.f(8);
    if (dm.v != 18 || Diamond::x != 42) return 14;

    if (NVD::x != 42 || NVD::sf(9) != 10 || NVD::smf<int>(1) != 11) return 15;

    // 11 + 22 + 5 + 8 + 8 + 9 = 63
    if (call_priv() != 63) return 16;

    if (UsingD::ux != 33 || &UsingD::ux != &UsingBt<int>::ux) return 17;
    if (UsingD::uv<long> != 44) return 18;

    LateD ld;
    if (LateD::lx != 77 || ld.lf(3) != 12) return 19;

    ConstrD cd;
    if (cd.g() != 2) return 20;

    return 0;
}

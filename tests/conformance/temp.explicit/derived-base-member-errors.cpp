// [temp.explicit]/4, [temp.explicit]/13, [class.member.lookup]: explicit
// instantiations naming members through a derived class must still diagnose
// non-template base members, explicit class template specialization bases,
// ambiguous base lookup (different types and multiple subobjects), hidden base
// members, using-declarations of member functions, duplicate/out-of-scope
// instantiations, mismatched exception specifications, instantiation after
// explicit specialization, undefined base members, and `template<>` explicit
// specializations through a derived class. WP-4871.
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 91:23 error "explicit instantiation refers to static data member 'B::x' that is not an instantiation"
//@ diag: 88:8 note "explicit instantiation refers here"
//@ diag: 92:24 error "explicit instantiation refers to member function 'B::f' that is not an instantiation"
//@ diag: 83:10 note "explicit instantiation refers here"
//@ diag: 93:24 error "explicit instantiation refers to member function 'B::sf' that is not an instantiation"
//@ diag: 84:17 note "explicit instantiation refers here"
//@ diag: 94:19 error "explicit instantiation refers to member function 'B::operator int' that is not an instantiation"
//@ diag: 85:5 note "explicit instantiation refers here"
//@ diag: 98:18 error "explicit instantiation refers to static data member 'B::x' that is not an instantiation"
//@ diag: 88:8 note "explicit instantiation refers here"
//@ diag: 99:19 error "explicit instantiation refers to member function 'B::f' that is not an instantiation"
//@ diag: 83:10 note "explicit instantiation refers here"
//@ diag: 108:27 error "explicit instantiation refers to static data member 'PrivB::x' that is not an instantiation"
//@ diag: 106:12 note "explicit instantiation refers here"
//@ diag: 109:28 error "explicit instantiation refers to member function 'PrivB::f' that is not an instantiation"
//@ diag: 104:10 note "explicit instantiation refers here"
//@ diag: 117:19 error "explicit instantiation refers to static data member 'ES<int>::x' that is not an instantiation"
//@ diag: 115:14 note "explicit instantiation refers here"
//@ diag: 118:20 error "explicit instantiation refers to member function 'ES<int>::f' that is not an instantiation"
//@ diag: 114:49 note "explicit instantiation refers here"
//@ diag: 126:20 error "member 'x' found in multiple base classes of different types"
//@ diag: 121:45 note "member found by ambiguous name lookup"
//@ diag: 123:45 note "member found by ambiguous name lookup"
//@ diag: 127:21 error "member 'f' found in multiple base classes of different types"
//@ diag: 121:53 note "member found by ambiguous name lookup"
//@ diag: 123:53 note "member found by ambiguous name lookup"
//@ diag: 136:21 error "non-static member 'f' found in multiple base-class subobjects of type 'SubBt<int>':"
//@ diag: 130:10 note "member found by ambiguous name lookup"
//@ diag: 137:21 error "non-static member 'mf' found in multiple base-class subobjects of type 'SubBt<int>':"
//@ diag: 131:29 note "member found by ambiguous name lookup"
//@ diag: 154:20 error "explicit instantiation refers to static data member 'HidD::x' that is not an instantiation"
//@ diag: 153:11 note "explicit instantiation refers here"
//@ diag: 155:21 error "explicit instantiation of 'f' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 156:21 error "explicit instantiation refers to member function 'HidD::vf' that is not an instantiation"
//@ diag: 151:10 note "explicit instantiation refers here"
//@ diag: 157:28 error "explicit instantiation of 'operator=' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 158:22 error "explicit instantiation refers to member function 'HidD::operator=' that is not an instantiation"
//@ diag: 148:8 note "explicit instantiation refers here"
//@ diag: 174:19 error "explicit instantiation of 'f' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 175:19 error "explicit instantiation of 'mf' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 176:14 error "explicit instantiation of 'operator int' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 182:22 error "explicit instantiation of 'f' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 188:24 error "explicit instantiation refers to static data member 'B::x' that is not an instantiation"
//@ diag: 88:8 note "explicit instantiation refers here"
//@ diag: 189:25 error "explicit instantiation of 'f' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 196:26 error "duplicate explicit instantiation of 'x'"
//@ diag: 195:20 note "previous explicit instantiation is here"
//@ diag: 198:34 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 197:21 note "explicit instantiation definition is here"
//@ diag: 207:22 error "explicit instantiation of 'x' not in a namespace enclosing 'N'"
//@ diag: 202:48 note "explicit instantiation refers here"
//@ diag: 208:23 error "explicit instantiation of 'f' not in a namespace enclosing 'N'"
//@ diag: 202:56 note "explicit instantiation refers here"
//@ diag: 214:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 212:40 note "explicit instantiation refers here"
//@ diag: 218:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 216:20 note "explicit instantiation refers here"
//@ diag: 226:26 warning "explicit instantiation of 'x' that occurs after an explicit specialization has no effect"
//@ diag: 223:35 note "previous template specialization is here"
//@ diag: 227:27 warning "explicit instantiation of 'f' that occurs after an explicit specialization has no effect"
//@ diag: 224:36 note "previous template specialization is here"
//@ diag: 232:25 error "no function template matches function template specialization 'f'"
//@ diag: 237:22 error "explicit instantiation of undefined static data member 'x' of class template 'UndefBt<int>'"
//@ diag: 235:48 note "explicit instantiation refers here"
//@ diag: 238:23 error "explicit instantiation of undefined member function 'f' of class template 'UndefBt<int>'"
//@ diag: 235:56 note "explicit instantiation refers here"

// 1. Non-template base members through derived class template and non-template derived class.
struct B {
    static int x;
    void f(int) {}
    static void sf(int) {}
    operator int() { return 0; }
    template <class U> void f(U) {}
};
int B::x = 0;

template <class T> struct DT : B {};
template int DT<int>::x;
template void DT<int>::f(int);
template void DT<int>::sf(int);
template DT<int>::operator int();
template void DT<int>::f<int>(int); // OK: explicit args select member template in base

struct ND : B {};
template int ND::x;
template void ND::f(int);

// 2. Private non-template base: no access error ([temp.explicit]/13), diagnoses non-instantiation.
class PrivB {
    static int x;
    void f(int) {}
};
int PrivB::x = 0;
template <class T> class PrivDT : private PrivB {};
template int PrivDT<int>::x;
template void PrivDT<int>::f(int);

// 3. Explicit class template specialization as base: members are not instantiations.
template <class T> struct ES { static int x; void f(int) {} };
template <class T> int ES<T>::x = 1;
template <> struct ES<int> { static int x; void f(int) {} };
int ES<int>::x = 2;
struct DES : ES<int> {};
template int DES::x;
template void DES::f(int);

// 4. Ambiguous base lookup (different base types and multiple subobjects).
template <class T> struct Amb1 { static int x; void f(int) {} };
template <class T> int Amb1<T>::x = 1;
template <class T> struct Amb2 { static int x; void f(double) {} };
template <class T> int Amb2<T>::x = 2;
struct AmbD : Amb1<int>, Amb2<int> {};
template int AmbD::x;
template void AmbD::f(int);

template <class T> struct SubBt {
    void f(int) {}
    template <class U> void mf(U) {}
};
struct Sub1 : SubBt<int> {};
struct Sub2 : SubBt<int> {};
struct SubD : Sub1, Sub2 {};
template void SubD::f(int);
template void SubD::mf<int>(int);

// 5. Hidden base members and implicitly declared special members.
template <class T> struct HidBt {
    static int x;
    void f(int) {}
    virtual void vf(int) {}
    HidBt& operator=(int) { return *this; }
};
template <class T> int HidBt<T>::x = 1;

struct HidD : HidBt<int> {
    static int x;
    void f(double) {}
    void vf(int) override {}
};
int HidD::x = 2;
template int HidD::x;
template void HidD::f(int);
template void HidD::vf(int);
template HidBt<int>& HidD::operator=(int);
template HidD& HidD::operator=(const HidD&);

// 6. Using-declarations of base member functions (direct and intermediate base).
template <class T> struct UBt {
    static int x;
    void f(int) {}
    template <class U> void mf(U) {}
    operator int() { return 0; }
};
template <class T> int UBt<T>::x = 1;

struct UD : UBt<int> {
    using UBt<int>::f;
    using UBt<int>::mf;
    using UBt<int>::operator int;
};
template void UD::f(int);
template void UD::mf<int>(int);
template UD::operator int();

struct UMid : UBt<int> {
    using UBt<int>::f;
};
struct UDeep : UMid {};
template void UDeep::f(int);

template <class T> struct UDT : B {
    using B::x;
    using B::f;
};
template int UDT<int>::x;
template void UDT<int>::f(int);

// 7. Duplicate explicit instantiation and extern-after-def across derived & base.
template <class T> struct DupBt { static int x; void f(int) {} };
template <class T> int DupBt<T>::x = 1;
struct DupD : DupBt<int> {};
template int DupD::x;
template int DupBt<int>::x;
template void DupD::f(int);
extern template void DupBt<int>::f(int);

// 8. Out-of-scope namespace checks the base template's enclosing namespace.
namespace N {
template <class T> struct ScopeBt { static int x; void f(int) {} };
template <class T> int ScopeBt<T>::x = 1;
}
namespace M {
struct ScopeD : N::ScopeBt<int> {};
template int ScopeD::x;
template void ScopeD::f(int);
}

// 9. Mismatched exception specification on base member (template and non-template).
template <class T> struct ExcBt { void f(int) noexcept {} };
struct ExcD : ExcBt<int> {};
template void ExcD::f(int) noexcept(false);

struct ExcB { void f(int) noexcept {} };
template <class T> struct ExcDT : ExcB {};
template void ExcDT<int>::f(int) noexcept(false);

// 10. Explicit instantiation after explicit member specialization (warning).
template <class T> struct AfterSpecBt { static int x; void f(int) {} };
template <class T> int AfterSpecBt<T>::x = 1;
template <> int AfterSpecBt<int>::x = 2;
template <> void AfterSpecBt<int>::f(int) {}
struct AfterSpecD : AfterSpecBt<int> {};
template int AfterSpecD::x;
template void AfterSpecD::f(int);

// 11. Explicit specialization `template<>` through derived class does NOT search bases.
template <class T> struct SpecBt { void f(int) {} };
struct SpecD : SpecBt<int> {};
template <> void SpecD::f(int) {}

// 12. Undefined base members report the base class template specialization.
template <class T> struct UndefBt { static int x; void f(int); };
struct UndefD : UndefBt<int> {};
template int UndefD::x;
template void UndefD::f(int);

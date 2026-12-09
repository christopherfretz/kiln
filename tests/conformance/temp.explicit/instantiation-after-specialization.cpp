// [temp.explicit]/12: an explicit instantiation that names a class template
// specialization, function template specialization, variable template
// specialization, or member of a class template specialization that has
// already been explicitly specialized has no effect. An explicit instantiation
// definition warns with -Winstantiation-after-specialization (noting the
// previous explicit specialization); an explicit instantiation declaration
// (`extern template`) is silently ignored. WP-4870.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 86:24 warning "explicit instantiation of 'x' that occurs after an explicit specialization has no effect"
//@ diag: 85:27 note "previous template specialization is here"
//@ diag: 87:24 warning "explicit instantiation of 'x' that occurs after an explicit specialization has no effect"
//@ diag: 85:27 note "previous template specialization is here"
//@ diag: 91:24 warning "explicit instantiation of 'y' that occurs after an explicit specialization has no effect"
//@ diag: 90:27 note "previous template specialization is here"
//@ diag: 96:24 warning "explicit instantiation of 'z' that occurs after an explicit specialization has no effect"
//@ diag: 95:27 note "previous template specialization is here"
//@ diag: 99:24 warning "explicit instantiation of 'no_pat' that occurs after an explicit specialization has no effect"
//@ diag: 98:27 note "previous template specialization is here"
//@ diag: 102:24 warning "explicit instantiation of 'inl' that occurs after an explicit specialization has no effect"
//@ diag: 101:27 note "previous template specialization is here"
//@ diag: 105:30 warning "explicit instantiation of 'cx' that occurs after an explicit specialization has no effect"
//@ diag: 104:37 note "previous template specialization is here"
//@ diag: 113:28 warning "explicit instantiation of 'y<int>' that occurs after an explicit specialization has no effect"
//@ diag: 112:31 note "previous template specialization is here"
//@ diag: 121:30 warning "explicit instantiation of 'mv<char>' that occurs after an explicit specialization has no effect"
//@ diag: 120:45 note "previous template specialization is here"
//@ diag: 132:34 warning "explicit instantiation of 'mv<char>' that occurs after an explicit specialization has no effect"
//@ diag: 131:37 note "previous template specialization is here"
//@ diag: 150:24 warning "explicit instantiation of 'SpecMem' that occurs after an explicit specialization has no effect"
//@ diag: 143:27 note "previous template specialization is here"
//@ diag: 151:24 warning "explicit instantiation of 'SpecMem' that occurs after an explicit specialization has no effect"
//@ diag: 144:27 note "previous template specialization is here"
//@ diag: 152:38 warning "explicit instantiation of 'operator=' that occurs after an explicit specialization has no effect"
//@ diag: 145:41 note "previous template specialization is here"
//@ diag: 153:38 warning "explicit instantiation of 'operator=' that occurs after an explicit specialization has no effect"
//@ diag: 146:41 note "previous template specialization is here"
//@ diag: 154:24 warning "explicit instantiation of 'operator int' that occurs after an explicit specialization has no effect"
//@ diag: 147:27 note "previous template specialization is here"
//@ diag: 155:24 warning "explicit instantiation of '~SpecMem' that occurs after an explicit specialization has no effect"
//@ diag: 148:27 note "previous template specialization is here"
//@ diag: 170:25 warning "explicit instantiation of 'SpecMem' that occurs after an explicit specialization has no effect"
//@ diag: 165:28 note "previous template specialization is here"
//@ diag: 171:40 warning "explicit instantiation of 'operator=' that occurs after an explicit specialization has no effect"
//@ diag: 166:43 note "previous template specialization is here"
//@ diag: 172:25 warning "explicit instantiation of 'operator int' that occurs after an explicit specialization has no effect"
//@ diag: 167:28 note "previous template specialization is here"
//@ diag: 173:25 warning "explicit instantiation of '~SpecMem' that occurs after an explicit specialization has no effect"
//@ diag: 168:28 note "previous template specialization is here"
//@ diag: 183:26 warning "explicit instantiation of 'SpecMem' that occurs after an explicit specialization has no effect"
//@ diag: 176:29 note "previous template specialization is here"
//@ diag: 184:42 warning "explicit instantiation of 'operator=' that occurs after an explicit specialization has no effect"
//@ diag: 178:45 note "previous template specialization is here"
//@ diag: 185:26 warning "explicit instantiation of 'operator int' that occurs after an explicit specialization has no effect"
//@ diag: 180:29 note "previous template specialization is here"
//@ diag: 199:29 warning "explicit instantiation of 'SpecMemTempl<int>' that occurs after an explicit specialization has no effect"
//@ diag: 193:44 note "previous template specialization is here"
//@ diag: 200:48 warning "explicit instantiation of 'operator=<int>' that occurs after an explicit specialization has no effect"
//@ diag: 194:63 note "previous template specialization is here"
//@ diag: 201:29 warning "explicit instantiation of 'operator int<int>' that occurs after an explicit specialization has no effect"
//@ diag: 197:44 note "previous template specialization is here"
//@ diag: 208:14 warning "explicit instantiation of 'f<int>' that occurs after an explicit specialization has no effect"
//@ diag: 206:17 note "previous template specialization is here"
//@ diag: 209:14 warning "explicit instantiation of 'f<int>' that occurs after an explicit specialization has no effect"
//@ diag: 206:17 note "previous template specialization is here"
//@ diag: 214:14 warning "explicit instantiation of 'v<int>' that occurs after an explicit specialization has no effect"
//@ diag: 213:17 note "previous template specialization is here"
//@ diag: 219:17 warning "explicit instantiation of 'Cls<int>' that occurs after an explicit specialization has no effect"
//@ diag: 218:20 note "previous template specialization is here"

// --- Static data members of a class template ---
template <class T> struct Sdm {
    static int x;
    static int y;
    static int z;
    static int no_pat;
    static inline int inl = 0;
    static constexpr int cx = 0;
};
template <class T> int Sdm<T>::x = 0;
template <class T> int Sdm<T>::y = 0;
template <class T> int Sdm<T>::z = 0;

template <> int Sdm<int>::x = 5;
template int Sdm<int>::x;
template int Sdm<int>::x;
extern template int Sdm<int>::x;

template <> int Sdm<int>::y;
template int Sdm<int>::y;
extern template int Sdm<int>::y;

template <> int Sdm<int>::z;
template <> int Sdm<int>::z = 9;
template int Sdm<int>::z;

template <> int Sdm<int>::no_pat = 11;
template int Sdm<int>::no_pat;

template <> int Sdm<int>::inl = 12;
template int Sdm<int>::inl;

template <> constexpr int Sdm<int>::cx = 13;
template const int Sdm<int>::cx;

// --- Static data member templates ---
struct NonTemplHost {
    template <class U> static int y;
};
template <class U> int NonTemplHost::y = 0;
template <> int NonTemplHost::y<int> = 5;
template int NonTemplHost::y<int>;
extern template int NonTemplHost::y<int>;

template <class T> struct TemplHost {
    template <class U> static int mv;
};
template <class T> template <class U> int TemplHost<T>::mv = 0;
template <> template <> int TemplHost<int>::mv<char> = 5;
template int TemplHost<int>::mv<char>;
extern template int TemplHost<int>::mv<char>;

template <class T> struct ExplClassHost {
    template <class U> static int mv;
};
template <> struct ExplClassHost<int> {
    template <class U> static int mv;
};
template <class U> int ExplClassHost<int>::mv = 0;
template <> int ExplClassHost<int>::mv<char> = 5;
template int ExplClassHost<int>::mv<char>;

// --- Special member functions of a class template ---
template <class T> struct SpecMem {
    SpecMem() {}
    SpecMem(int) {}
    SpecMem& operator=(int) { return *this; }
    SpecMem& operator=(const SpecMem&) { return *this; }
    operator int() { return 0; }
    ~SpecMem() {}
};
template <> SpecMem<int>::SpecMem() {}
template <> SpecMem<int>::SpecMem(int) {}
template <> SpecMem<int>& SpecMem<int>::operator=(int) { return *this; }
template <> SpecMem<int>& SpecMem<int>::operator=(const SpecMem<int>&) { return *this; }
template <> SpecMem<int>::operator int() { return 5; }
template <> SpecMem<int>::~SpecMem() {}

template SpecMem<int>::SpecMem();
template SpecMem<int>::SpecMem(int);
template SpecMem<int>& SpecMem<int>::operator=(int);
template SpecMem<int>& SpecMem<int>::operator=(const SpecMem<int>&);
template SpecMem<int>::operator int();
template SpecMem<int>::~SpecMem();

extern template SpecMem<int>::SpecMem();
extern template SpecMem<int>::SpecMem(int);
extern template SpecMem<int>& SpecMem<int>::operator=(int);
extern template SpecMem<int>& SpecMem<int>::operator=(const SpecMem<int>&);
extern template SpecMem<int>::operator int();
extern template SpecMem<int>::~SpecMem();

// Forward explicit specialization declarations of special members.
template <> SpecMem<long>::SpecMem(int);
template <> SpecMem<long>& SpecMem<long>::operator=(int);
template <> SpecMem<long>::operator int();
template <> SpecMem<long>::~SpecMem();

template SpecMem<long>::SpecMem(int);
template SpecMem<long>& SpecMem<long>::operator=(int);
template SpecMem<long>::operator int();
template SpecMem<long>::~SpecMem();

// Forward explicit specialization followed by explicit specialization definition.
template <> SpecMem<short>::SpecMem(int);
template <> SpecMem<short>::SpecMem(int) {}
template <> SpecMem<short>& SpecMem<short>::operator=(int);
template <> SpecMem<short>& SpecMem<short>::operator=(int) { return *this; }
template <> SpecMem<short>::operator int();
template <> SpecMem<short>::operator int() { return 5; }

template SpecMem<short>::SpecMem(int);
template SpecMem<short>& SpecMem<short>::operator=(int);
template SpecMem<short>::operator int();

// --- Member template special members ---
template <class T> struct SpecMemTempl {
    template <class U> SpecMemTempl(U) {}
    template <class U> SpecMemTempl& operator=(U) { return *this; }
    template <class U> operator U() { return U{}; }
};
template <> template <> SpecMemTempl<int>::SpecMemTempl(int) {}
template <> template <> SpecMemTempl<int>& SpecMemTempl<int>::operator=<int>(int) {
    return *this;
}
template <> template <> SpecMemTempl<int>::operator int() { return 5; }

template SpecMemTempl<int>::SpecMemTempl(int);
template SpecMemTempl<int>& SpecMemTempl<int>::operator=<int>(int);
template SpecMemTempl<int>::operator int();

// --- Non-member function templates, variable templates, and class templates ---
namespace N {
template <class T> int f(T) { return 0; }
template <> int f<int>(int);
template <> int f<int>(int) { return 5; }
template int f<int>(int);
template int f(int);
extern template int f<int>(int);

template <class T> int v = 0;
template <> int v<int> = 5;
template int v<int>;
extern template int v<int>;

template <class T> struct Cls { int x; };
template <> struct Cls<int> { int y; };
template struct Cls<int>;
} // namespace N

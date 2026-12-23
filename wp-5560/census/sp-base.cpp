using info = decltype(^^int);
struct S { }; template<class T> struct CT { };
struct A1 : [: ^^S :] { };              struct C1 : S { };
struct A2 : [: ^^CT<int> :] { };        struct C2 : CT<int> { };
struct A3 : [: ^^CT :]<int> { };

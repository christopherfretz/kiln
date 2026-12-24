export module using_enum_routes_mod;

export namespace lib_e { enum class E { a = 4 }; using enum E; inline int own() { return static_cast<int>(a); } }
export namespace lib_d { enum class E { a = 4 }; using E::a;   inline int own() { return static_cast<int>(a); } }
export namespace lib_e { template <class T> int tmpl(T) { return static_cast<int>(a); } }
export namespace lib_d { template <class T> int tmpl(T) { return static_cast<int>(a); } }
export namespace lib_e { inline int blk() { using enum E; return static_cast<int>(a); } }
export namespace lib_d { inline int blk() { using E::a;   return static_cast<int>(a); } }

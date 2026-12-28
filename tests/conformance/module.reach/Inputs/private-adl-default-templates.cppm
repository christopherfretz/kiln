export module private_adl_default_templates;
import private_adl_default;
export template <class T> int adl(T s) { return f(s, 0); }
export template <class T> int qual(T s) { return n::f(s, 0); }
export template <class T> auto missing(T s) -> decltype(only(s, 0)) { return only(s, 0); }

export module gnu_explicit_specialization;
// On the definition only: an explicit specialization has not got it.
export template <class T> void later();
template <class T> [[gnu::noreturn]] void later() { for (;;) {} }
template <> void later<int>() {}
// On the first declaration: it has.
export template <class T> __attribute__((noreturn)) void first();
template <class T> void first() { for (;;) {} }
template <> void first<int>();
// A use formed the specialization before it was written: it has.
export template <class T> void formed();
template <class T> [[gnu::noreturn]] void formed() { for (;;) {} }
using Formed = decltype(formed<int>());
template <> void formed<int>();

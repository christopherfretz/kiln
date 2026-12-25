// The second unit of ../p1-member-alias-*-run.cpp. It instantiates first what
// the requirements name.
#include "member_alias.h"
static_assert(yes<X>() && !no<X>() && var<X> && yes<int>() && var<int>);
template <class T> template <class U> typename M<T>::template Front<U> M<T>::front(U) { return {}; }
template <class T> template <class U> typename M<T>::template Skip<U> M<T>::skip(U) { return {}; }
template <class T> template <class U> typename M<T>::template Rest<U> M<T>::rest(U) { return {}; }
template <class T> template <class U> typename M<T>::template Behind<U> M<T>::behind(U) { return {}; }
template <class T> template <class U> typename M<T>::template Call<U> M<T>::call(U) { return {}; }
template <class T> template <class U> typename M<T>::template Wait<U> M<T>::wait(U) { return {}; }
template M<X>::Front<int> M<X>::front(int);
template M<X>::Front<char> M<X>::front(char);
template M<X>::Skip<int> M<X>::skip(int);
template M<X>::Skip<char> M<X>::skip(char);
template M<X>::Rest<int> M<X>::rest(int);
template M<X>::Rest<char> M<X>::rest(char);
template M<X>::Behind<int> M<X>::behind(int);
template M<X>::Behind<char> M<X>::behind(char);
template M<X>::Call<int> M<X>::call(int);
template M<X>::Call<char> M<X>::call(char);
template M<X>::Wait<int> M<X>::wait(int);
template M<X>::Wait<char> M<X>::wait(char);
template M<int>::Front<int> M<int>::front(int);
template M<int>::Front<char> M<int>::front(char);
template M<int>::Skip<int> M<int>::skip(int);
template M<int>::Skip<char> M<int>::skip(char);
template M<int>::Rest<int> M<int>::rest(int);
template M<int>::Rest<char> M<int>::rest(char);
template M<int>::Behind<int> M<int>::behind(int);
template M<int>::Behind<char> M<int>::behind(char);
template M<int>::Call<int> M<int>::call(int);
template M<int>::Call<char> M<int>::call(char);
template M<int>::Wait<int> M<int>::wait(int);
template M<int>::Wait<char> M<int>::wait(char);

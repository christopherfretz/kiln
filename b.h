namespace NS { template<class T> using F = typename PICK<typename U<T>::type>::type; template<class T> constexpr bool q = PICK<T>::value; }

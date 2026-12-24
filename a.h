namespace NS { template<class T> using F = typename PICK<T>::type; template<class T> constexpr bool q = PICK<T>::value; }

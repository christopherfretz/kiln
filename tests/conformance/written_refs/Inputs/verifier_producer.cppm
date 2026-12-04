export module verifier_producer;
export template<class T> struct C { friend struct T::template B<int>; };

#ifndef TD_PICK_H
#define TD_PICK_H
struct Y { static constexpr bool v = true, w = true; };
template <class T> concept C1 = T::v;
template <class T> concept C2 = C1<T> && T::w;
#endif

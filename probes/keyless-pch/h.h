template <class T> struct isp { static constexpr bool value = sizeof(T) == 2; };
template <class T> constexpr bool isp_v = isp<T>::value;
template <class T> constexpr int bv = 5;
template <class T> requires isp_v<T> constexpr char bv<T *> = 1;
template <class T> int nv = 5;
template <class T> requires isp_v<T> char nv<T *> = 1;
constexpr int first = sizeof(bv<short *>) + sizeof(nv<short *>);
template <class T> concept H1 = sizeof(bv<T *>) > 2;
constexpr bool h1 = H1<short>;

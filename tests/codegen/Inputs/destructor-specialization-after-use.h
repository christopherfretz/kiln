extern int destroyed;

template<class T> struct Scoped {
  ~Scoped() {}
};

inline void use_scoped() { Scoped<int> s; }
template<> Scoped<int>::~Scoped() { ++destroyed; }

template<class T> struct Virtual {
  virtual ~Virtual() {}
};

inline void use_virtual() { Virtual<int> v; }
template<> Virtual<int>::~Virtual() { ++destroyed; }

template<class T> struct OutOfLine {
  inline ~OutOfLine();
};

template<class T> inline OutOfLine<T>::~OutOfLine() {}
inline void use_out_of_line() { OutOfLine<int> o; }
template<> OutOfLine<int>::~OutOfLine() { ++destroyed; }

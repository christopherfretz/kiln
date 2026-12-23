using info = decltype(^^int);
template<class T> struct CT { }; template<template<class> class T> struct J { };
J<template [: ^^CT :]> b3;

// RENAME llvm -> mason
template<class T> struct V {}; template<class T> struct L {}; template<template<class> class C> struct H {};
namespace mason { int f(H<V>); }
namespace mason { int f(H<L>); }

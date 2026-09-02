CC ?= cc
CXX ?= c++

CPPFLAGS += -I../include
CFLAGS += -std=c11 -Wall -Wextra -Werror -pedantic
CXXFLAGS += -std=c++17 -Wall -Wextra -Werror -pedantic

.PHONY: check check-c check-cpp

check: check-c check-cpp

check-c:
	$(CC) $(CPPFLAGS) $(CFLAGS) -fsyntax-only native_abi_header.c

check-cpp:
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) -fsyntax-only native_abi_header.cpp

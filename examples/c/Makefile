# Builds the static library with cargo, then links the example.

ROOT := ../..
export CARGO_TARGET_DIR ?= $(ROOT)/target
LIB := $(CARGO_TARGET_DIR)/release/libfractura_markdown_ffi.a

CFLAGS ?= -O2 -std=c99 -Wall -Wextra -Wpedantic
CPPFLAGS += -I$(ROOT)/crates/fractura-markdown-ffi/include
ifeq ($(shell uname -s),Linux)
LDLIBS += -lpthread -ldl -lm
endif

parse: main.c $(LIB)
	$(CC) $(CFLAGS) $(CPPFLAGS) -o $@ main.c $(LIB) $(LDLIBS)

$(LIB): FORCE
	cargo build --release -p fractura-markdown-ffi --manifest-path $(ROOT)/Cargo.toml

clean:
	rm -f parse

.PHONY: clean FORCE

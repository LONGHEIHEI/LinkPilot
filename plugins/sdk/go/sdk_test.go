package pluginsdk

import (
	"bufio"
	"bytes"
	"errors"
	"io"
	"strings"
	"testing"
)

func TestReadBoundedLineEOFAndLimits(t *testing.T) {
	reader := bufio.NewReaderSize(strings.NewReader("{\"a\":1}\r\n"), 64)
	line, err := readBoundedLine(reader, 1024)
	if err != nil || string(line) != `{"a":1}` {
		t.Fatalf("first line: %q err=%v", line, err)
	}
	// Closing EOF with no remaining bytes must be reported as io.EOF, not an
	// empty successful line, otherwise read loops spin forever.
	line, err = readBoundedLine(reader, 1024)
	if !errors.Is(err, io.EOF) || len(line) != 0 {
		t.Fatalf("eof line: %q err=%v", line, err)
	}

	final := bufio.NewReaderSize(strings.NewReader("tail-without-newline"), 64)
	line, err = readBoundedLine(final, 1024)
	if !errors.Is(err, io.EOF) || string(line) != "tail-without-newline" {
		t.Fatalf("final line: %q err=%v", line, err)
	}

	oversized := bufio.NewReaderSize(bytes.NewReader(bytes.Repeat([]byte("a"), 17)), 64)
	if _, err := readBoundedLine(oversized, 16); !errors.Is(err, errLineTooLong) {
		t.Fatalf("expected errLineTooLong, got %v", err)
	}
}

func TestDecodeParamsRejectsMalformedJSON(t *testing.T) {
	var target struct {
		Key string `json:"key"`
	}
	if err := decodeParams([]byte(`{"key":"value"}`), &target); err != nil || target.Key != "value" {
		t.Fatalf("decode valid params: %+v err=%v", target, err)
	}
	if err := decodeParams([]byte(`[]`), &target); err == nil {
		t.Fatal("expected array params to fail")
	}
}

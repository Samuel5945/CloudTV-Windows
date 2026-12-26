using TorrentSharp.Wrap;
using TorrentSharp.Wrap.Enums;

namespace CloudTv.Desktop.Services;

/// <summary>
/// Restricts the pieces libtorrent actively fetches to a small band around the
/// playback position.
///
/// libtorrent's default picker is rarest-first across every piece of the file
/// (all pieces inherit the same file priority), so with a big movie it can
/// download 10%+ of the torrent before the piece containing the first readable
/// media data completes. libtorrent only uses priorities to order requests — it
/// still pulls "low" pieces once the high ones are fully requested — so the
/// window is strict: a band (~12 MB) near the read position is High and
/// everything else is DoNotDownload, sliding as the stream advances or seeks.
/// </summary>
internal sealed class PieceWindowPriority
{
    private readonly TorrentManager _manager;
    private readonly int _fileIndex;
    private readonly int _firstPiece;
    private readonly int _lastPiece;
    private readonly int _windowPieces;
    private int _windowStart = -1;

    public int WindowPieces => _windowPieces;

    public PieceWindowPriority(TorrentManager manager, int fileIndex, int firstPiece, int lastPiece, long fileSize)
    {
        _manager = manager;
        _fileIndex = fileIndex;
        _firstPiece = firstPiece;
        _lastPiece = Math.Max(firstPiece, lastPiece);
        var pieceCount = _lastPiece - _firstPiece + 1;
        var averagePieceSize = Math.Max(1L, fileSize / Math.Max(1, pieceCount));
        var fromBytes = (int)Math.Ceiling(12 * 1024 * 1024 / (double)averagePieceSize);
        _windowPieces = Math.Clamp(fromBytes, 2, Math.Max(2, Math.Min(24, pieceCount)));
    }

    public void Initialise()
    {
        var priorities = new FileDownloadPriority[_manager.PieceCount];
        for (var i = 0; i < priorities.Length; i++)
        {
            priorities[i] = FileDownloadPriority.DoNotDownload;
        }

        var end = Math.Min(_lastPiece, _firstPiece + _windowPieces - 1);
        for (var i = _firstPiece; i <= end; i++)
        {
            priorities[i] = FileDownloadPriority.High;
        }

        _manager.SetPiecePriorities(priorities);
        _windowStart = _firstPiece;
    }

    /// <summary>Called after a read with the new stream position; slides the window when needed.</summary>
    public void Report(long position)
    {
        try
        {
            var piece = _manager.MapFileRange(_fileIndex, Math.Max(0, position), 1).Piece;
            if (piece < _firstPiece || piece > _lastPiece)
            {
                return;
            }

            if (_windowStart >= 0 && piece >= _windowStart && piece < _windowStart + _windowPieces)
            {
                return;
            }

            var newStart = Math.Min(piece, _lastPiece - _windowPieces + 1);
            newStart = Math.Max(_firstPiece, newStart);
            if (newStart == _windowStart)
            {
                return;
            }

            ApplyWindow(newStart);
        }
        catch
        {
            // Priority hints must never break playback.
        }
    }

    private void ApplyWindow(int newStart)
    {
        var oldStart = _windowStart;
        _windowStart = newStart;
        var newEnd = Math.Min(_lastPiece, newStart + _windowPieces - 1);
        for (var i = newStart; i <= newEnd; i++)
        {
            if (i < oldStart || i >= oldStart + _windowPieces)
            {
                _manager.SetPiecePriority(i, FileDownloadPriority.High);
            }
        }

        if (oldStart < 0)
        {
            return;
        }

        var oldEnd = Math.Min(_lastPiece, oldStart + _windowPieces - 1);
        for (var i = oldStart; i <= oldEnd; i++)
        {
            if (i < newStart || i > newEnd)
            {
                _manager.SetPiecePriority(i, FileDownloadPriority.DoNotDownload);
            }
        }
    }
}

/// <summary>Pass-through stream that reports the read position after each read.</summary>
internal sealed class PositionTrackingStream : Stream
{
    private readonly Stream _inner;
    private readonly Action<long> _onRead;

    public PositionTrackingStream(Stream inner, Action<long> onRead)
    {
        _inner = inner;
        _onRead = onRead;
    }

    public override bool CanRead => _inner.CanRead;
    public override bool CanSeek => _inner.CanSeek;
    public override bool CanWrite => false;
    public override long Length => _inner.Length;
    public override long Position
    {
        get => _inner.Position;
        set => _inner.Position = value;
    }

    public override async ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken = default)
    {
        var read = await _inner.ReadAsync(buffer, cancellationToken);
        if (read > 0)
        {
            _onRead(_inner.Position);
        }

        return read;
    }

    public override Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken cancellationToken) =>
        ReadAsync(buffer.AsMemory(offset, count), cancellationToken).AsTask();

    public override int Read(byte[] buffer, int offset, int count)
    {
        var read = _inner.Read(buffer, offset, count);
        if (read > 0)
        {
            _onRead(_inner.Position);
        }

        return read;
    }

    public override long Seek(long offset, SeekOrigin origin) => _inner.Seek(offset, origin);
    public override void Flush() => _inner.Flush();
    public override void SetLength(long value) => throw new NotSupportedException();
    public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();

    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            _inner.Dispose();
        }

        base.Dispose(disposing);
    }

    public override async ValueTask DisposeAsync()
    {
        await _inner.DisposeAsync();
        await base.DisposeAsync();
    }
}

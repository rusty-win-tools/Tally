using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private async Task OpenInput(string[] inputs)
    {
        if (Occupied) throw new InvalidOperationException("Finish the current operation before opening a file.");
        if (inputs is not [var path] || !LocalInputPaths(inputs))
            throw new InvalidDataException("Choose one local estimate or price image.");
        await EnsureEstimate();
        switch (Path.GetExtension(path).ToLowerInvariant())
        {
            case ".json": await Replace(true, inputs); break;
            case ".png" or ".jpg" or ".jpeg" or ".webp" or ".bmp": await ReadImage(inputs); break;
            default: throw new InvalidDataException("Use Tally JSON or a PNG, JPEG, WebP or BMP image.");
        }
    }

    private void EnableDrop()
    {
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            args.AcceptedOperation = Occupied || hostDialog ? DataPackageOperation.None : DataPackageOperation.Copy;
            args.DragUIOverride.Caption = "Open an estimate or review a price image";
        };
        Root.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            if (hostDialog || hostCheckingClose || Occupied) return;
            await GuardAsync(async () =>
            {
                string path;
                var deferral = args.GetDeferral();
                try
                {
                    var items = await args.DataView.GetStorageItemsAsync();
                    if (items.Count != 1 || items[0] is not StorageFile file || string.IsNullOrWhiteSpace(file.Path))
                        throw new InvalidDataException("Drop just one local file, not a folder.");
                    path = file.Path;
                }
                finally { deferral.Complete(); }
                if (!hostClosing && !hostCheckingClose && !hostDialog) await OpenInput([path]);
            });
        };
    }
}

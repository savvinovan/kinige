import { Component, type ErrorInfo, type ReactNode } from "react";
import { withTranslation, type WithTranslation } from "react-i18next";
import "./error-boundary.css";

interface ErrorBoundaryProps extends WithTranslation {
  children: ReactNode;
  /** Called once when a render error is caught (wired to `logFrontendEvent("render_crash")`). */
  onCrash?: () => void;
  /** Reload handler; defaults to `window.location.reload()`. */
  onReload?: () => void;
}

interface ErrorBoundaryState {
  crashed: boolean;
}

class ErrorBoundaryInner extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { crashed: false };

  static getDerivedStateFromError(): ErrorBoundaryState {
    return { crashed: true };
  }

  componentDidCatch(_error: Error, _info: ErrorInfo) {
    this.props.onCrash?.();
  }

  private handleReload = () => {
    if (this.props.onReload) {
      this.props.onReload();
    } else {
      window.location.reload();
    }
  };

  render() {
    if (!this.state.crashed) return this.props.children;
    const { t } = this.props;
    return (
      <main className="error-boundary" role="alert">
        <div className="error-boundary__card">
          <h1 className="error-boundary__title">{t("errorBoundary.title")}</h1>
          <p className="error-boundary__body">{t("errorBoundary.body")}</p>
          <button type="button" className="error-boundary__button" onClick={this.handleReload}>
            {t("errorBoundary.reload")}
          </button>
        </div>
      </main>
    );
  }
}

/** Catches unhandled render errors so a React crash never leaves an empty WebView (KINIG-48). */
export const ErrorBoundary = withTranslation()(ErrorBoundaryInner);
